package esing.estab.tablet;

import android.net.ssl.SSLSockets;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.math.BigInteger;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.security.cert.CertificateException;
import java.security.cert.X509Certificate;
import java.util.Arrays;
import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLSocket;
import javax.net.ssl.TrustManager;
import javax.net.ssl.X509TrustManager;
import org.bouncycastle.crypto.CryptoException;
import org.bouncycastle.crypto.agreement.srp.SRP6Client;
import org.bouncycastle.crypto.agreement.srp.SRP6StandardGroups;
import org.bouncycastle.crypto.digests.SHA256Digest;
import org.bouncycastle.util.BigIntegers;

final class WifiPairing {
    private static final String CODE_ALPHABET = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
    private static final int CREDENTIAL_LENGTH = 24;
    private static final String EXPORTER_LABEL = "EXPORTER-Channel-Binding";
    private static final String SERVER_LABEL = "EsTab Wi-Fi v1 server";
    private static final String CLIENT_LABEL = "EsTab Wi-Fi v1 client";
    private static final String PIN_SERVER_LABEL = "EsTab Wi-Fi PIN v1 server";
    private static final String PIN_CLIENT_LABEL = "EsTab Wi-Fi PIN v1 client";
    private static final byte[] PIN_REQUEST =
            Arrays.copyOf("ESTAB-PIN-v1".getBytes(StandardCharsets.US_ASCII), 32);
    private static final byte[] SRP_IDENTITY = "EsTab".getBytes(StandardCharsets.US_ASCII);
    private static final int READY = 1;
    private static final int BUSY = 2;
    static final int HEARTBEAT_ACK = 'H';

    static String normalizeCredential(String value) {
        StringBuilder code = new StringBuilder(CREDENTIAL_LENGTH);
        for (int index = 0; index < value.length(); index++) {
            char ch = value.charAt(index);
            if (ch == '-' || Character.isWhitespace(ch)) {
                continue;
            }
            ch = Character.toUpperCase(ch);
            if (CODE_ALPHABET.indexOf(ch) < 0 || code.length() == CREDENTIAL_LENGTH) {
                return "";
            }
            code.append(ch);
        }
        return code.length() == CREDENTIAL_LENGTH ? code.toString() : "";
    }

    static boolean isPin(String value) {
        if (value.length() != 6) {
            return false;
        }
        for (int index = 0; index < value.length(); index++) {
            if (value.charAt(index) < '0' || value.charAt(index) > '9') {
                return false;
            }
        }
        return true;
    }

    static SSLSocket wrap(Socket socket, String host, int port) throws IOException {
        try {
            SSLContext context = SSLContext.getInstance("TLS");
            context.init(null, new TrustManager[] { new PairingCertificate() }, null);
            return (SSLSocket) context.getSocketFactory().createSocket(socket, host, port, true);
        } catch (GeneralSecurityException error) {
            throw new IOException("无法初始化 Wi-Fi 加密连接", error);
        }
    }

    static String authenticate(SSLSocket socket, String code) throws IOException {
        socket.setSoTimeout(6000);
        socket.setUseClientMode(true);
        socket.setEnabledProtocols(new String[] {"TLSv1.3"});
        SSLSockets.setUseSessionTickets(socket, false);
        socket.startHandshake();
        byte[] channel = SSLSockets.exportKeyingMaterial(socket, EXPORTER_LABEL, new byte[0], 32);
        if (channel == null || channel.length != 32) {
            throw new IOException("无法验证当前 Wi-Fi 连接");
        }
        DataInputStream input = new DataInputStream(socket.getInputStream());
        OutputStream output = socket.getOutputStream();
        byte[] received = new byte[32];
        input.readFully(received);
        boolean firstPairing = isPin(code);
        try {
            byte[] key;
            if (firstPairing) {
                key = pairWithPin(input, output, code);
                input.readFully(received);
            } else {
                key = code.getBytes(StandardCharsets.US_ASCII);
            }
            Mac mac = Mac.getInstance("HmacSHA256");
            mac.init(new SecretKeySpec(key, "HmacSHA256"));
            if (!MessageDigest.isEqual(received,
                    proof(mac, firstPairing ? PIN_SERVER_LABEL : SERVER_LABEL, channel))) {
                throw new IOException(firstPairing ? "PIN 不匹配，请核对 Windows 显示的 PIN"
                        : "已保存的配对与这台电脑不匹配，请重新输入 PIN");
            }
            output.write(proof(mac, firstPairing ? PIN_CLIENT_LABEL : CLIENT_LABEL, channel));
            output.flush();
        } catch (GeneralSecurityException error) {
            throw new IOException("无法生成 Wi-Fi 配对凭据", error);
        }
        int status = input.readUnsignedByte();
        if (status == BUSY) {
            throw new IOException("电脑已有平板连接，请先断开原连接");
        }
        if (status != READY) {
            throw new IOException("电脑拒绝了 Wi-Fi 配对");
        }
        if (!firstPairing) {
            return code;
        }
        byte[] credential = new byte[CREDENTIAL_LENGTH];
        input.readFully(credential);
        String saved = new String(credential, StandardCharsets.US_ASCII);
        if (!saved.equals(normalizeCredential(saved))) {
            throw new IOException("电脑发来的重连凭据无效");
        }
        return saved;
    }

    private static byte[] pairWithPin(DataInputStream input, OutputStream output, String pin)
            throws IOException, GeneralSecurityException {
        output.write(PIN_REQUEST);
        output.flush();
        int status = input.readUnsignedByte();
        if (status == 2) {
            throw new IOException("PIN 已更新，请输入 Windows 终端显示的新 PIN");
        }
        if (status == 3) {
            throw new IOException("请稍候再尝试配对");
        }
        if (status != READY) {
            throw new IOException("电脑拒绝了 PIN 配对");
        }
        byte[] salt = new byte[16];
        byte[] serverPublic = new byte[256];
        input.readFully(salt);
        input.readFully(serverPublic);
        SRP6Client client = new SRP6Client();
        client.init(SRP6StandardGroups.rfc5054_2048, new SHA256Digest(), new SecureRandom());
        BigInteger clientPublic = client.generateClientCredentials(
                salt, SRP_IDENTITY, pin.getBytes(StandardCharsets.US_ASCII));
        try {
            BigInteger shared = client.calculateSecret(new BigInteger(1, serverPublic));
            output.write(BigIntegers.asUnsignedByteArray(256, clientPublic));
            output.flush();
            return MessageDigest.getInstance("SHA-256").digest(BigIntegers.asUnsignedByteArray(256, shared));
        } catch (CryptoException error) {
            throw new IOException("电脑发来的 PIN 配对公值无效", error);
        }
    }

    private static byte[] proof(Mac mac, String role, byte[] channel) {
        mac.update(role.getBytes(StandardCharsets.US_ASCII));
        return mac.doFinal(channel);
    }

    private static final class PairingCertificate implements X509TrustManager {
        @Override
        public void checkServerTrusted(X509Certificate[] chain, String authType)
                throws CertificateException {
            if (chain == null || chain.length != 1) {
                throw new CertificateException("Expected EsTab's temporary certificate");
            }
            chain[0].checkValidity();
            try {
                chain[0].verify(chain[0].getPublicKey());
            } catch (GeneralSecurityException error) {
                throw new CertificateException("Invalid EsTab certificate", error);
            }
            // The caller verifies the peer on this handshake before sending any pen data.
        }

        @Override
        public void checkClientTrusted(X509Certificate[] chain, String authType)
                throws CertificateException {
            throw new CertificateException("EsTab does not accept client certificates");
        }

        @Override
        public X509Certificate[] getAcceptedIssuers() {
            return new X509Certificate[0];
        }
    }

    private WifiPairing() {
    }
}
