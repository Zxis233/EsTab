package esing.estab.tablet;

import java.io.Closeable;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.SocketException;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import javax.net.ssl.SSLSocket;

final class TabletLink implements AutoCloseable {
    private static final long HEARTBEAT_INTERVAL = TimeUnit.MILLISECONDS.toNanos(800);

    interface Listener {
        void onConnected(TabletLink source, String credential);
        void onClosed(TabletLink source, String reason);
    }

    private final ArrayBlockingQueue<byte[]> reports = new ArrayBlockingQueue<>(256);
    private final AtomicBoolean closed = new AtomicBoolean();
    private final Thread worker;
    private volatile Socket socket;
    private volatile ServerSocket waitingSocket;
    private volatile boolean connected;
    private volatile String readFailure;

    TabletLink(String host, int port, String code, boolean wait, byte[] header, Listener listener) {
        worker = new Thread(() -> run(host, port, code, wait, header, listener), "EsTab TCP");
    }

    void start() {
        worker.start();
    }

    boolean offer(byte[] report) {
        if (closed.get()) {
            return false;
        }
        if (!connected) {
            return true;
        }
        if (!reports.offer(report)) {
            close();
            return false;
        }
        return true;
    }

    private void run(String host, int port, String code, boolean wait, byte[] header, Listener listener) {
        String reason = "已断开";
        try (Socket connection = wait ? accept(host, port) : connect(host, port)) {
            connection.setTcpNoDelay(true);
            if (code == null) {
                streamReports(connection.getOutputStream(), header, listener, null);
            } else {
                String peer = connection.getInetAddress().getHostAddress();
                try (SSLSocket wifi = WifiPairing.wrap(connection, peer, connection.getPort())) {
                    String credential = WifiPairing.authenticate(wifi, code);
                    wifi.setSoTimeout(4500);
                    watchHeartbeats(wifi.getInputStream());
                    streamReports(wifi.getOutputStream(), header, listener, credential);
                }
            }
        } catch (IOException error) {
            if (!closed.get()) {
                reason = "连接已结束 · " + error.getMessage();
            }
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
        } finally {
            closed.set(true);
            reports.clear();
            listener.onClosed(this, readFailure != null ? readFailure : reason);
        }
    }

    private Socket connect(String host, int port) throws IOException {
        Socket connection = track(new Socket());
        try {
            connection.connect(new InetSocketAddress(host, port), 3000);
            return connection;
        } catch (IOException error) {
            closeQuietly(connection);
            throw error;
        }
    }

    private Socket accept(String host, int port) throws IOException {
        try (ServerSocket listener = new ServerSocket()) {
            waitingSocket = listener;
            if (closed.get()) {
                throw new SocketException("连接已取消");
            }
            listener.setReuseAddress(true);
            listener.bind(new InetSocketAddress(host, port));
            return track(listener.accept());
        } finally {
            waitingSocket = null;
        }
    }

    private Socket track(Socket connection) throws IOException {
        socket = connection;
        if (closed.get()) {
            closeQuietly(connection);
            throw new SocketException("连接已取消");
        }
        return connection;
    }

    private void streamReports(OutputStream output, byte[] header, Listener listener, String credential)
            throws IOException, InterruptedException {
        output.write(header);
        output.flush();
        connected = true;
        listener.onConnected(this, credential);
        long nextHeartbeat = System.nanoTime();
        while (!closed.get()) {
            long now = System.nanoTime();
            long untilHeartbeat = nextHeartbeat - now;
            if (untilHeartbeat <= 0) {
                output.write(Wire.HEARTBEAT);
                output.flush();
                nextHeartbeat = now + HEARTBEAT_INTERVAL;
                continue;
            }
            byte[] report = reports.poll(untilHeartbeat, TimeUnit.NANOSECONDS);
            if (report != null) {
                output.write(report);
            }
        }
    }

    private void watchHeartbeats(InputStream input) {
        Thread reader = new Thread(() -> {
            try {
                while (!closed.get()) {
                    if (input.read() != WifiPairing.HEARTBEAT_ACK) {
                        throw new IOException("电脑已关闭连接");
                    }
                }
            } catch (IOException error) {
                if (!closed.get()) {
                    readFailure = "Wi-Fi 连接已断开 · " + error.getMessage();
                    close();
                }
            }
        }, "EsTab Wi-Fi 心跳");
        reader.start();
    }

    @Override
    public void close() {
        if (closed.compareAndSet(false, true)) {
            worker.interrupt();
            closeQuietly(waitingSocket);
            closeQuietly(socket);
        }
    }

    private static void closeQuietly(Closeable socket) {
        if (socket != null) {
            try { socket.close(); } catch (IOException ignored) { }
        }
    }
}
