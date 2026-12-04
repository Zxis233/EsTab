package esing.estab.tablet;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

final class Wire {
    private static final int IN_RANGE = 1;
    private static final int CONTACT = 2;
    private static final int SAMPLE_WITH_ANGLES = 2;
    static final int PRIMARY = 4;
    static final int SECONDARY = 8;
    static final byte[] HEARTBEAT = {1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0};

    static byte[] header(int width, int height) {
        if (width < 2 || width > 65535 || height < 2 || height > 65535) {
            throw new IllegalArgumentException("Unsupported capture area dimensions");
        }
        return ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN)
                .put((byte) 'E').put((byte) 'S').put((byte) 'T').put((byte) 1)
                .putShort((short) width).putShort((short) height).array();
    }

    static byte[] sample(int x, int y, int pressure, boolean inRange, boolean contact,
            int buttons, long eventTime, boolean hasAngles, int tiltCentidegrees,
            int orientationCentidegrees) {
        int flags = (buttons & (PRIMARY | SECONDARY))
                | (inRange ? IN_RANGE : 0) | (contact ? CONTACT : 0);
        ByteBuffer report = ByteBuffer.allocate(hasAngles ? 20 : 16).order(ByteOrder.LITTLE_ENDIAN)
                .put((byte) (hasAngles ? SAMPLE_WITH_ANGLES : 0)).put((byte) flags)
                .putShort((short) x).putShort((short) y).putShort((short) pressure)
                .putLong(eventTime);
        if (hasAngles) {
            report.putShort((short) tiltCentidegrees).putShort((short) orientationCentidegrees);
        }
        return report.array();
    }

    private Wire() {
    }
}
