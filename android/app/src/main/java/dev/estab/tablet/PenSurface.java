package dev.estab.tablet;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.hardware.input.InputManager;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import java.util.Locale;

final class PenSurface extends View implements InputManager.InputDeviceListener {
    interface Listener {
        void onLog(String message);
        void onSample(byte[] report);
        void onResize();
    }

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Listener listener;
    private final PenKeyState penKeys = new PenKeyState();
    private final int borderColor;
    private final int cursorColor;
    private boolean inRange;
    private boolean contact;
    private int buttonState;
    private float x;
    private float y;
    private float pressure;
    private float fullPressure;
    private long lastMoveLog;
    private int lastPenDevice = Integer.MIN_VALUE;

    PenSurface(Context context, Listener listener) {
        super(context);
        this.listener = listener;
        borderColor = context.getColor(R.color.pen_surface_border);
        cursorColor = context.getColor(R.color.accent);
        setFocusable(true);
        setFocusableInTouchMode(true);
        setContentDescription("手写笔采集区");
        setBackgroundColor(context.getColor(R.color.pen_surface_background));
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        getContext().getSystemService(InputManager.class).registerInputDeviceListener(this, null);
    }

    @Override
    protected void onDetachedFromWindow() {
        getContext().getSystemService(InputManager.class).unregisterInputDeviceListener(this);
        clearPen();
        super.onDetachedFromWindow();
    }

    @Override
    public void onInputDeviceAdded(int deviceId) {
    }

    @Override
    public void onInputDeviceChanged(int deviceId) {
        if (!isXiaomiPenKeyboard(InputDevice.getDevice(deviceId))) {
            onInputDeviceRemoved(deviceId);
        }
    }

    @Override
    public void onInputDeviceRemoved(int deviceId) {
        if (penKeys.removeDevice(deviceId) && inRange) {
            publish(SystemClock.uptimeMillis());
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        int index = findPen(event);
        logEvent("touch", event, index);
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_CANCEL) {
            leave(event.getEventTime());
            return true;
        }
        if (index < 0) {
            return true;
        }

        boolean penChanged = index == event.getActionIndex();
        boolean penDown = (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_POINTER_DOWN)
                && penChanged;
        boolean penUp = action == MotionEvent.ACTION_UP
                || (action == MotionEvent.ACTION_POINTER_UP && penChanged);
        InputDevice.MotionRange range = pressureRange(event);
        if (penDown && action == MotionEvent.ACTION_DOWN) {
            requestUnbufferedDispatch(event);
        }
        if (action == MotionEvent.ACTION_MOVE) {
            for (int history = 0; history < event.getHistorySize(); history++) {
                emit(event.getHistoricalX(index, history), event.getHistoricalY(index, history),
                        normalizePressure(event.getHistoricalPressure(index, history), range),
                        true, true, buttonState, event.getHistoricalEventTime(history));
            }
        }
        boolean nextContact = penDown || (!penUp && (contact || action == MotionEvent.ACTION_MOVE));
        emit(event.getX(index), event.getY(index), normalizePressure(event.getPressure(index), range),
                true, nextContact, event.getButtonState(), event.getEventTime());
        return true;
    }

    @Override
    public boolean onHoverEvent(MotionEvent event) {
        int index = findPen(event);
        logEvent("hover", event, index);
        if (index < 0) {
            return super.onHoverEvent(event);
        }
        if (event.getActionMasked() == MotionEvent.ACTION_HOVER_EXIT) {
            if (!contact) {
                leave(event.getEventTime());
            }
        } else if (!contact) {
            emit(event.getX(index), event.getY(index), 0,
                    true, false, event.getButtonState(), event.getEventTime());
        }
        return true;
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        int index = findPen(event);
        logEvent("generic", event, index);
        int action = event.getActionMasked();
        if (action != MotionEvent.ACTION_BUTTON_PRESS && action != MotionEvent.ACTION_BUTTON_RELEASE) {
            return super.onGenericMotionEvent(event);
        }
        if (index < 0 && !(inRange && event.isFromSource(InputDevice.SOURCE_STYLUS))) {
            return super.onGenericMotionEvent(event);
        }
        int buttons = event.getButtonState();
        if (action == MotionEvent.ACTION_BUTTON_PRESS) {
            buttons |= event.getActionButton();
        } else {
            buttons &= ~event.getActionButton();
        }
        emit(index >= 0 ? event.getX(index) : x, index >= 0 ? event.getY(index) : y,
                pressure, true, contact, buttons, event.getEventTime());
        return true;
    }

    boolean handlePenKey(KeyEvent event) {
        int button = switch (event.getKeyCode()) {
            case KeyEvent.KEYCODE_PAGE_UP -> Wire.PRIMARY;
            case KeyEvent.KEYCODE_PAGE_DOWN -> Wire.SECONDARY;
            default -> 0;
        };
        if (button == 0 || !event.isFromSource(InputDevice.SOURCE_KEYBOARD)
                || !isXiaomiPenKeyboard(event.getDevice())) {
            return false;
        }
        int action = event.getAction();
        boolean press = action == KeyEvent.ACTION_DOWN && event.getRepeatCount() == 0;
        if ((press || action == KeyEvent.ACTION_UP)
                && penKeys.update(event.getDeviceId(), button, press) && inRange) {
            publish(event.getEventTime());
        }
        return true;
    }

    private static boolean isXiaomiPenKeyboard(InputDevice device) {
        return device != null && device.getVendorId() == 0x1915 && device.getProductId() == 0xeaea
                && "Xiaomi Smart Pen".equalsIgnoreCase(device.getName());
    }

    void clearPen() {
        penKeys.clear();
        leave(SystemClock.uptimeMillis());
    }

    void setFullPressure(float maximum) {
        fullPressure = PressureMapping.isCustomMaximum(maximum) ? maximum : 0;
    }

    private void leave(long time) {
        if (inRange) {
            emit(x, y, 0, false, false, 0, time);
        }
    }

    private void emit(float x, float y, float force, boolean inRange, boolean contact,
            int buttons, long eventTime) {
        this.x = x;
        this.y = y;
        this.inRange = inRange;
        this.contact = contact;
        pressure = contact ? force : 0;
        buttonState = buttons;
        publish(eventTime);
        postInvalidateOnAnimation();
    }

    private void publish(long eventTime) {
        if (getWidth() > 1 && getHeight() > 1) {
            int wireButtons = inRange ? penKeys.held() | motionButtons() : 0;
            listener.onSample(Wire.sample(
                    unit(x / (getWidth() - 1)), unit(y / (getHeight() - 1)), unit(pressure),
                    inRange, contact, wireButtons, eventTime));
        }
    }

    private int motionButtons() {
        return ((buttonState & MotionEvent.BUTTON_STYLUS_PRIMARY) != 0 ? Wire.PRIMARY : 0)
                | ((buttonState & MotionEvent.BUTTON_STYLUS_SECONDARY) != 0 ? Wire.SECONDARY : 0);
    }

    private void logEvent(String route, MotionEvent event, int penIndex) {
        int action = event.getActionMasked();
        boolean move = action == MotionEvent.ACTION_MOVE || action == MotionEvent.ACTION_HOVER_MOVE;
        if (move && event.getEventTime() - lastMoveLog < 100 && event.getButtonState() == buttonState) {
            return;
        }
        if (move) {
            lastMoveLog = event.getEventTime();
        }
        int index = penIndex >= 0 ? penIndex : event.getActionIndex();
        if (penIndex >= 0 && event.getDeviceId() != lastPenDevice) {
            lastPenDevice = event.getDeviceId();
            InputDevice device = event.getDevice();
            InputDevice.MotionRange range = pressureRange(event);
            listener.onLog("笔设备 " + lastPenDevice + " · "
                    + (device != null ? device.getName() : "未知")
                    + (range != null ? " · 压力量程 " + range.getMin() + "–" + range.getMax() : ""));
        }
        int actionButton = action == MotionEvent.ACTION_BUTTON_PRESS || action == MotionEvent.ACTION_BUTTON_RELEASE
                ? event.getActionButton() : 0;
        listener.onLog(String.format(Locale.ROOT,
                "%d %s %s dev=%d src=%#x tool=%d p=%.4f xy=%.1f,%.1f keys=%#x edge=%#x history=%d",
                event.getEventTime(), route, MotionEvent.actionToString(event.getAction()),
                event.getDeviceId(), event.getSource(), event.getToolType(index),
                event.getPressure(index), event.getX(index), event.getY(index),
                event.getButtonState(), actionButton, event.getHistorySize()));
    }

    private static int findPen(MotionEvent event) {
        for (int index = 0; index < event.getPointerCount(); index++) {
            int tool = event.getToolType(index);
            if (tool == MotionEvent.TOOL_TYPE_STYLUS || tool == MotionEvent.TOOL_TYPE_ERASER) {
                return index;
            }
        }
        return -1;
    }

    private static InputDevice.MotionRange pressureRange(MotionEvent event) {
        InputDevice device = event.getDevice();
        return device == null ? null : device.getMotionRange(MotionEvent.AXIS_PRESSURE, event.getSource());
    }

    private float normalizePressure(float value, InputDevice.MotionRange range) {
        float minimum = range == null ? 0 : range.getMin();
        float span = range == null ? 0 : range.getRange();
        return PressureMapping.normalize(value, minimum, span, fullPressure);
    }

    private static int unit(float value) {
        return Math.round(Math.max(0, Math.min(1, value)) * 65535);
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        float density = getResources().getDisplayMetrics().density;
        paint.setStyle(Paint.Style.STROKE);
        paint.setColor(borderColor);
        paint.setStrokeWidth(density);
        canvas.drawRect(density, density, getWidth() - density, getHeight() - density, paint);
        if (inRange) {
            paint.setColor(cursorColor);
            float radius = (contact ? 5 + 5 * Math.max(0, Math.min(1, pressure)) : 6) * density;
            canvas.drawCircle(x, y, radius, paint);
        }
    }

    @Override
    protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
        super.onSizeChanged(width, height, oldWidth, oldHeight);
        if (oldWidth > 0 && oldHeight > 0 && (width != oldWidth || height != oldHeight)) {
            listener.onResize();
        }
    }
}
