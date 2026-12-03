package dev.estab.tablet;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.graphics.Color;
import android.graphics.Typeface;
import android.os.Bundle;
import android.text.InputType;
import android.util.Log;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import java.util.ArrayDeque;

public final class MainActivity extends Activity {
    private static final String LOG_TAG = "EsTab";
    private static final int LOG_LIMIT = 180;

    private final ArrayDeque<String> events = new ArrayDeque<>();
    private EditText host;
    private EditText port;
    private Button connect;
    private Button showLog;
    private TextView status;
    private TextView logText;
    private ScrollView logScroll;
    private LinearLayout logPanel;
    private PenSurface surface;
    private TabletLink link;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(Color.WHITE);
        root.setPadding(dp(12), dp(4), dp(12), dp(8));

        LinearLayout toolbar = new LinearLayout(this);
        toolbar.setGravity(Gravity.CENTER_VERTICAL);
        host = edit("电脑地址", "127.0.0.1", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        port = edit("端口", "27183", InputType.TYPE_CLASS_NUMBER);
        toolbar.addView(host, new LinearLayout.LayoutParams(0, -2, 2));
        toolbar.addView(port, new LinearLayout.LayoutParams(dp(86), -2));
        connect = button("连接", ignored -> toggleConnection());
        toolbar.addView(connect);
        showLog = button("隐藏日志", ignored -> toggleLog());
        toolbar.addView(showLog);
        root.addView(toolbar);

        status = new TextView(this);
        status.setTextSize(14);
        status.setPadding(dp(4), 0, 0, dp(6));
        status.setText("未连接 · 可在下方悬停、书写或按侧键检查事件");
        root.addView(status, new LinearLayout.LayoutParams(-1, -2));

        FrameLayout capture = new FrameLayout(this);
        surface = new PenSurface(this, new PenSurface.Listener() {
            @Override
            public void onLog(String message) {
                record(message);
            }

            @Override
            public void onSample(byte[] report) {
                if (link != null && !link.offer(report)) {
                    disconnect("连接已结束 · 笔事件发送不及");
                }
            }

            @Override
            public void onResize() {
                if (link != null) {
                    disconnect("绘写区尺寸已变，请重新连接");
                }
            }
        });
        capture.addView(surface, new FrameLayout.LayoutParams(-1, -1));
        buildLogPanel(capture);
        root.addView(capture, new LinearLayout.LayoutParams(-1, 0, 1));
        setContentView(root);
        surface.requestFocus();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (surface == null) {
            return;
        }
        if (!hasFocus) {
            surface.clearPen();
            return;
        }
        WindowInsetsController controller = surface.getWindowInsetsController();
        if (controller != null) {
            controller.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
            controller.hide(WindowInsets.Type.systemBars());
        }
    }

    private void buildLogPanel(FrameLayout capture) {
        logPanel = new LinearLayout(this);
        logPanel.setOrientation(LinearLayout.VERTICAL);
        logPanel.setPadding(dp(8), 0, dp(8), dp(4));
        logPanel.setBackgroundColor(Color.rgb(235, 241, 249));
        LinearLayout actions = new LinearLayout(this);
        actions.addView(button("复制日志", ignored -> {
            ClipboardManager clipboard = getSystemService(ClipboardManager.class);
            clipboard.setPrimaryClip(ClipData.newPlainText("EsTab 笔事件", String.join("\n", events)));
        }));
        actions.addView(button("清空", ignored -> {
            events.clear();
            refreshLog();
        }));
        logPanel.addView(actions);
        logText = new TextView(this);
        logText.setTextSize(11);
        logText.setTypeface(Typeface.MONOSPACE);
        logScroll = new ScrollView(this);
        logScroll.addView(logText);
        logPanel.addView(logScroll, new LinearLayout.LayoutParams(-1, 0, 1));
        capture.addView(logPanel, new FrameLayout.LayoutParams(-1, dp(145), Gravity.BOTTOM));
    }

    private void toggleLog() {
        boolean show = logPanel.getVisibility() != View.VISIBLE;
        logPanel.setVisibility(show ? View.VISIBLE : View.GONE);
        showLog.setText(show ? "隐藏日志" : "显示日志");
        if (show) {
            refreshLog();
        }
        surface.requestFocus();
    }

    private void toggleConnection() {
        if (link != null) {
            disconnect("已断开");
            return;
        }
        String address = host.getText().toString().trim();
        int number;
        try {
            number = Integer.parseInt(port.getText().toString().trim());
        } catch (NumberFormatException error) {
            number = 0;
        }
        if (address.isEmpty() || number < 1 || number > 65535
                || surface.getWidth() < 2 || surface.getHeight() < 2) {
            status.setText("请确认电脑地址和端口，等待绘写区准备完成");
            return;
        }

        getSystemService(InputMethodManager.class).hideSoftInputFromWindow(host.getWindowToken(), 0);
        surface.requestFocus();
        surface.clearPen();
        byte[] header = Wire.header(surface.getWidth(), surface.getHeight());
        link = new TabletLink(address, number, header, new TabletLink.Listener() {
            @Override
            public void onConnected(TabletLink source) {
                runOnUiThread(() -> {
                    if (link == source) {
                        status.setText("已连接 · " + address);
                        record("TCP 已连接 · " + address);
                    }
                });
            }

            @Override
            public void onClosed(TabletLink source, String reason) {
                runOnUiThread(() -> {
                    if (link == source) {
                        disconnect(reason);
                    }
                });
            }
        });
        status.setText("连接中…");
        connect.setText("断开");
        link.start();
    }

    private void disconnect(String reason) {
        TabletLink previous = link;
        link = null;
        if (previous != null) {
            previous.close();
        }
        surface.clearPen();
        connect.setText("连接");
        status.setText(reason);
        record(reason);
    }

    @Override
    protected void onPause() {
        if (link != null) {
            disconnect("已断开 · App 离开前台");
        } else {
            surface.clearPen();
        }
        super.onPause();
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        boolean penKey = surface != null && surface.handlePenKey(event);
        if (penKey || (surface != null && surface.hasFocus())) {
            record(event.getEventTime() + " KEY " + event.getAction()
                    + " code=" + KeyEvent.keyCodeToString(event.getKeyCode())
                    + " scan=" + event.getScanCode() + " repeat=" + event.getRepeatCount()
                    + " dev=" + event.getDeviceId() + " src=0x" + Integer.toHexString(event.getSource())
                    + (penKey ? " XiaomiSmartPen" : ""));
        }
        return penKey || super.dispatchKeyEvent(event);
    }

    private void record(String message) {
        Log.d(LOG_TAG, message);
        if (events.size() == LOG_LIMIT) {
            events.removeFirst();
        }
        events.addLast(message);
        if (logPanel.getVisibility() == View.VISIBLE) {
            refreshLog();
        }
    }

    private void refreshLog() {
        logText.setText(String.join("\n", events));
        logScroll.post(() -> logScroll.scrollTo(0, logText.getHeight()));
    }

    private EditText edit(String hint, String value, int inputType) {
        EditText field = new EditText(this);
        field.setHint(hint);
        field.setContentDescription(hint);
        field.setText(value);
        field.setInputType(inputType);
        field.setSingleLine();
        field.setTextSize(15);
        return field;
    }

    private Button button(String label, View.OnClickListener onClick) {
        Button button = new Button(this);
        button.setText(label);
        button.setAllCaps(false);
        button.setOnClickListener(onClick);
        return button;
    }

    private int dp(int dp) {
        return Math.round(dp * getResources().getDisplayMetrics().density);
    }
}
