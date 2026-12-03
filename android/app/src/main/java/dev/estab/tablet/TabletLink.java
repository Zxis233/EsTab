package dev.estab.tablet;

import java.io.IOException;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

final class TabletLink implements AutoCloseable {
    interface Listener {
        void onConnected(TabletLink source);
        void onClosed(TabletLink source, String reason);
    }

    private final Socket socket = new Socket();
    private final ArrayBlockingQueue<byte[]> reports = new ArrayBlockingQueue<>(256);
    private final AtomicBoolean closed = new AtomicBoolean();
    private final Thread worker;

    TabletLink(String host, int port, byte[] header, Listener listener) {
        worker = new Thread(() -> run(host, port, header, listener), "EsTab TCP");
    }

    void start() {
        worker.start();
    }

    boolean offer(byte[] report) {
        if (closed.get()) {
            return false;
        }
        if (!reports.offer(report)) {
            close();
            return false;
        }
        return true;
    }

    private void run(String host, int port, byte[] header, Listener listener) {
        String reason = "已断开";
        try (socket) {
            socket.connect(new InetSocketAddress(host, port), 3000);
            socket.setTcpNoDelay(true);
            OutputStream output = socket.getOutputStream();
            output.write(header);
            listener.onConnected(this);
            while (!closed.get()) {
                byte[] report = reports.poll(800, TimeUnit.MILLISECONDS);
                output.write(report != null ? report : Wire.HEARTBEAT);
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
            listener.onClosed(this, reason);
        }
    }

    @Override
    public void close() {
        if (closed.compareAndSet(false, true)) {
            worker.interrupt();
            try {
                socket.close();
            } catch (IOException ignored) {
                // The socket may already have been closed by the writer.
            }
        }
    }
}
