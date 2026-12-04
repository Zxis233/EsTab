package esing.estab.tablet;

final class PressureMapping {
    static boolean isCustomMaximum(float maximum) {
        return Float.isFinite(maximum) && maximum > 0;
    }

    static float normalize(float pressure, float systemMinimum, float systemRange, float maximum) {
        float normalized = pressure;
        if (maximum > 0) {
            normalized = pressure / maximum;
        } else if (systemRange > 0) {
            normalized = (pressure - systemMinimum) / systemRange;
        }
        return Math.max(0, Math.min(1, normalized));
    }

    private PressureMapping() {
    }
}
