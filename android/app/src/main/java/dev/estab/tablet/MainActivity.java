package dev.estab.tablet;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.SharedPreferences;
import android.graphics.Typeface;
import android.net.ConnectivityManager;
import android.net.LinkAddress;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.os.Bundle;
import android.text.InputFilter;
import android.text.InputType;
import android.util.Log;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.Switch;
import android.widget.TextView;
import java.net.Inet4Address;
import java.util.ArrayDeque;
import java.util.LinkedHashSet;
import org.json.JSONArray;
import org.json.JSONException;

public final class MainActivity extends Activity {
    private static final String LOG_TAG = "EsTab";
    private static final int LOG_LIMIT = 180;
    private static final int DEFAULT_PORT = 27183;
    private static final String USB_HOST = "127.0.0.1";
    private static final String LAST_WIFI_HOST = "wifi_host";
    private static final String WIFI_HOST_HISTORY = "wifi_host_history";
    private static final String FULL_PRESSURE = "full_pressure";
    private static final String SEND_PEN_ANGLES = "send_pen_angles";
    private static final int USB = 0;
    private static final int WIFI_CONNECT = 1;
    private static final int WIFI_WAIT = 2;

    private final ArrayDeque<String> events = new ArrayDeque<>();
    private SharedPreferences connections;
    private Spinner mode;
    private EditText host;
    private Button hostHistory;
    private EditText port;
    private EditText pairingPin;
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
        connections = getSharedPreferences("connections", MODE_PRIVATE);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setPadding(dp(12), dp(4), dp(12), dp(8));

        LinearLayout toolbar = new LinearLayout(this);
        toolbar.setGravity(Gravity.CENTER_VERTICAL);
        mode = new Spinner(this);
        mode.setContentDescription("连接方式");
        ArrayAdapter<String> modes = new ArrayAdapter<>(
                this, android.R.layout.simple_spinner_item, new String[] {"USB", "Wi-Fi 连接电脑", "Wi-Fi 等待电脑"});
        modes.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
        mode.setAdapter(modes);
        mode.setSelection(connections.getInt("link_mode", USB));
        toolbar.addView(mode, new LinearLayout.LayoutParams(dp(170), -2));
        host = edit("电脑局域网 IP", "", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        port = edit("端口", "", InputType.TYPE_CLASS_NUMBER);
        toolbar.addView(host, new LinearLayout.LayoutParams(0, -2, 2));
        hostHistory = button("▾", this::showHostHistory);
        hostHistory.setContentDescription("选择历史 IP");
        toolbar.addView(hostHistory, new LinearLayout.LayoutParams(dp(48), -2));
        toolbar.addView(port, new LinearLayout.LayoutParams(dp(86), -2));
        connect = button("连接", ignored -> toggleConnection());
        toolbar.addView(connect);
        showLog = button("显示日志", ignored -> toggleLog());
        toolbar.addView(showLog);
        toolbar.addView(button("笔设置", ignored -> showPenSettings()));
        root.addView(toolbar);

        pairingPin = edit("Windows 显示的 6 位配对 PIN", "",
                InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD);
        pairingPin.setFilters(new InputFilter[] {new InputFilter.LengthFilter(6)});
        root.addView(pairingPin, new LinearLayout.LayoutParams(-1, -2));
        mode.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View item, int position, long id) {
                if (link == null) {
                    refreshConnectionFields();
                }
            }

            @Override
            public void onNothingSelected(AdapterView<?> parent) {
            }
        });
        refreshConnectionFields();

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
        surface.setFullPressure(connections.getFloat(FULL_PRESSURE, 0));
        surface.setSendPenAngles(connections.getBoolean(SEND_PEN_ANGLES, false));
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
        logPanel.setVisibility(View.GONE);
        logPanel.setOrientation(LinearLayout.VERTICAL);
        logPanel.setPadding(dp(8), 0, dp(8), dp(4));
        logPanel.setBackgroundColor(getColor(R.color.panel_background));
        LinearLayout actions = new LinearLayout(this);
        actions.addView(button("复制日志", ignored -> {
            ClipboardManager clipboard = getSystemService(ClipboardManager.class);
            clipboard.setPrimaryClip(ClipData.newPlainText("EsTab 笔事件", String.join("\n", events)));
        }));
        actions.addView(button("清空", ignored -> {
            events.clear();
            surface.resetLoggedDevice();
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

    private void showPenSettings() {
        float saved = connections.getFloat(FULL_PRESSURE, 0);
        boolean savedAngles = connections.getBoolean(SEND_PEN_ANGLES, false);
        EditText maximum = edit("满程压感（留空使用系统量程）", PressureMapping.isCustomMaximum(saved)
                ? Float.toString(saved) : "", InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_DECIMAL);
        maximum.setSelectAllOnFocus(true);
        Switch angles = new Switch(this);
        angles.setText("倾角与倾斜方向");
        angles.setChecked(savedAngles);
        angles.setMinHeight(dp(48));

        LinearLayout content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);
        content.setPadding(dp(24), 0, dp(24), 0);
        content.addView(maximum, new LinearLayout.LayoutParams(-1, -2));
        content.addView(angles, new LinearLayout.LayoutParams(-1, -2));

        AlertDialog dialog = new AlertDialog.Builder(this)
                .setTitle("笔设置")
                .setMessage("满程压感可填日志中的 p 值，例如 0.70。发送倾角需要新版 Windows 接收器。")
                .setView(content)
                .setNeutralButton("恢复默认压感", (window, which) -> savePenSettings(0, savedAngles))
                .setNegativeButton("取消", null)
                .setPositiveButton("保存", null)
                .create();
        dialog.setOnDismissListener(ignored -> surface.requestFocus());
        dialog.show();
        dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(ignored -> {
            String text = maximum.getText().toString().trim();
            float value;
            try {
                value = text.isEmpty() ? 0 : Float.parseFloat(text);
            } catch (NumberFormatException error) {
                value = Float.NaN;
            }
            if (!text.isEmpty() && !PressureMapping.isCustomMaximum(value)) {
                maximum.setError("请输入大于 0 的压感值，例如 0.70");
                return;
            }
            savePenSettings(value, angles.isChecked());
            dialog.dismiss();
        });
    }

    private void savePenSettings(float maximum, boolean sendAngles) {
        SharedPreferences.Editor editor = connections.edit().putBoolean(SEND_PEN_ANGLES, sendAngles);
        if (maximum > 0) {
            editor.putFloat(FULL_PRESSURE, maximum);
        } else {
            editor.remove(FULL_PRESSURE);
        }
        editor.apply();
        surface.setFullPressure(maximum);
        surface.setSendPenAngles(sendAngles);
    }

    private boolean wifiMode() {
        return mode.getSelectedItemPosition() == WIFI_CONNECT || wifiWaitMode();
    }

    private boolean wifiWaitMode() {
        return mode.getSelectedItemPosition() == WIFI_WAIT;
    }

    private LinkedHashSet<String> savedWifiHosts() {
        LinkedHashSet<String> hosts = new LinkedHashSet<>();
        String lastHost = connections.getString(LAST_WIFI_HOST, "").trim();
        if (!lastHost.isEmpty()) {
            hosts.add(lastHost);
        }
        try {
            JSONArray history = new JSONArray(connections.getString(WIFI_HOST_HISTORY, "[]"));
            for (int i = 0; i < history.length(); i++) {
                String address = history.optString(i, "").trim();
                if (!address.isEmpty()) {
                    hosts.add(address);
                }
            }
        } catch (JSONException error) {
            Log.w(LOG_TAG, "Could not read Wi-Fi connection history", error);
        }
        return hosts;
    }

    private void showHostHistory(View anchor) {
        PopupMenu popup = new PopupMenu(this, anchor, Gravity.END);
        LinkedHashSet<String> hosts = savedWifiHosts();
        if (hosts.isEmpty()) {
            popup.getMenu().add("暂无连接历史").setEnabled(false);
        }
        for (String address : hosts) {
            popup.getMenu().add(address);
        }
        popup.setOnMenuItemClickListener(item -> {
            host.setText(item.getTitle());
            host.setSelection(host.length());
            return true;
        });
        popup.show();
    }

    private void rememberWifiHost(SharedPreferences.Editor saved, String address) {
        LinkedHashSet<String> hosts = new LinkedHashSet<>();
        hosts.add(address);
        hosts.addAll(savedWifiHosts());
        saved.putString(LAST_WIFI_HOST, address)
                .putString(WIFI_HOST_HISTORY, new JSONArray(hosts).toString());
    }

    private void refreshConnectionFields() {
        boolean wifi = wifiMode();
        boolean wait = wifiWaitMode();
        host.setHint(wait ? "平板 Wi-Fi IP" : "电脑局域网 IP");
        host.setText(wait ? wifiAddress() : (wifi ? connections.getString(LAST_WIFI_HOST, "") : USB_HOST));
        hostHistory.setVisibility(wifi && !wait ? View.VISIBLE : View.GONE);
        port.setText(Integer.toString(connections.getInt(wifi ? "wifi_port" : "usb_port", DEFAULT_PORT)));
        pairingPin.setVisibility(wifi ? View.VISIBLE : View.GONE);
        pairingPin.setHint(savedWifiCredential().isEmpty()
                ? "Windows 显示的 6 位配对 PIN" : "已配对，重连时 PIN 可留空");
        connect.setText(wait ? "等待连接" : "连接");
        enableConnectionFields(true);
    }

    private void enableConnectionFields(boolean enabled) {
        mode.setEnabled(enabled);
        boolean editHost = enabled && mode.getSelectedItemPosition() == WIFI_CONNECT;
        host.setEnabled(editHost);
        hostHistory.setEnabled(editHost);
        port.setEnabled(enabled);
        pairingPin.setEnabled(enabled);
    }

    private String savedWifiCredential() {
        return WifiPairing.normalizeCredential(connections.getString("wifi_code", ""));
    }

    private void toggleConnection() {
        if (link != null) {
            disconnect("已断开");
            return;
        }
        int selectedMode = mode.getSelectedItemPosition();
        boolean wifi = wifiMode();
        boolean wait = wifiWaitMode();
        String address = wait ? wifiAddress() : (wifi ? host.getText().toString().trim() : USB_HOST);
        if (wait) {
            host.setText(address);
            if (address.isEmpty()) {
                status.setText("请先把平板连接到 Wi-Fi");
                return;
            }
        }
        String pin = pairingPin.getText().toString();
        if (wifi && !pin.isEmpty() && !WifiPairing.isPin(pin)) {
            status.setText("请输入 6 位纯数字 PIN");
            return;
        }
        String code = wifi ? (pin.isEmpty() ? savedWifiCredential() : pin) : null;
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
        if (wifi && code.isEmpty()) {
            status.setText("请输入 Windows 接收器显示的 6 位 PIN");
            return;
        }
        int connectedPort = number;
        String transport = wifi ? "Wi-Fi" : "USB";

        getSystemService(InputMethodManager.class).hideSoftInputFromWindow(host.getWindowToken(), 0);
        surface.requestFocus();
        surface.clearPen();
        byte[] header = Wire.header(surface.getWidth(), surface.getHeight());
        link = new TabletLink(address, connectedPort, code, wait, header, new TabletLink.Listener() {
            @Override
            public void onConnected(TabletLink source, String credential) {
                runOnUiThread(() -> {
                    if (link == source) {
                        SharedPreferences.Editor saved = connections.edit()
                                .putInt("link_mode", selectedMode)
                                .putInt(wifi ? "wifi_port" : "usb_port", connectedPort);
                        if (wifi) {
                            saved.putString("wifi_code", credential);
                            pairingPin.setText("");
                            pairingPin.setHint("已配对，重连时 PIN 可留空");
                        }
                        if (selectedMode == WIFI_CONNECT) {
                            rememberWifiHost(saved, address);
                        }
                        saved.apply();
                        status.setText("已连接 · " + transport);
                        record(transport + " 已连接");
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
        status.setText(wait ? "等待电脑连接 · " + address + ":" + connectedPort
                : (wifi ? "正在验证 Wi-Fi 配对…" : "正在连接 USB…"));
        connect.setText("断开");
        enableConnectionFields(false);
        link.start();
    }

    private void disconnect(String reason) {
        TabletLink previous = link;
        link = null;
        if (previous != null) {
            previous.close();
        }
        surface.clearPen();
        enableConnectionFields(true);
        connect.setText(wifiWaitMode() ? "等待连接" : "连接");
        status.setText(reason);
        record(reason);
    }

    private String wifiAddress() {
        ConnectivityManager manager = getSystemService(ConnectivityManager.class);
        for (Network network : manager.getAllNetworks()) {
            NetworkCapabilities capabilities = manager.getNetworkCapabilities(network);
            if (capabilities == null || !capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) {
                continue;
            }
            LinkProperties properties = manager.getLinkProperties(network);
            if (properties != null) {
                for (LinkAddress link : properties.getLinkAddresses()) {
                    if (link.getAddress() instanceof Inet4Address address && !address.isLinkLocalAddress()) {
                        return address.getHostAddress();
                    }
                }
            }
        }
        return "";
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
