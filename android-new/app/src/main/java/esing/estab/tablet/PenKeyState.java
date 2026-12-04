package esing.estab.tablet;

final class PenKeyState {
    private int deviceId = -1;
    private int held;

    int held() {
        return held;
    }

    boolean update(int device, int button, boolean down) {
        int previous = held;
        if (down) {
            held = (deviceId == device ? held : 0) | button;
            deviceId = device;
        } else if (deviceId == device) {
            held &= ~button;
            if (held == 0) {
                deviceId = -1;
            }
        }
        return held != previous;
    }

    boolean removeDevice(int device) {
        return deviceId == device && clear();
    }

    boolean clear() {
        boolean changed = held != 0;
        deviceId = -1;
        held = 0;
        return changed;
    }
}
