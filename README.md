# EsTab

用小米平板 5 Pro 作为 Windows 11 的无屏数位板。Windows 接收器使用 Rust，Android 诊断版用原生 View 采集笔事件。

## Windows 托盘与设置

双击 `dist/estab-tray.exe` 打开设置。如果旧命令行接收器仍占用同一端口，先在旧终端按 `Ctrl+C`。

- **连接**。选择 USB 或常用的 Wi-Fi 连接方向，再点「启动接收器」。USB 可刷新并选择已授权的平板，启动时会设置 ADB 转发。已手动转发或使用本机模拟时选择「仅监听本机」。Wi-Fi 启动后，「配对密码」会显示 6 位 PIN，双击即可复制。
- **本机监听地址**。选择「Wi-Fi · 平板连接电脑」后，在「监听地址」中勾选一个或多个物理网卡 IPv4，可用「刷新地址」重新读取。选中的地址共用同一端口。单独选择「所有 IPv4（0.0.0.0）」时，监听范围包括 VPN 和虚拟网卡。启动后可查看实际地址，或点「复制 IP」。平板端填写可达的电脑 IP 和端口。
- **目标屏幕**。默认跟随 Windows 主屏，也可以按屏幕编号和分辨率选一块屏幕。选择自动保存，平板下次连接时生效。连接状态会显示实际映射的屏幕。选定的屏幕暂时拔掉时，下次连接会暂用主屏。
- **侧键**。「互换侧键」会保存新的橡皮键选择。要配置某个应用，输入程序名和快捷键，点「添加或更新」，再保存侧键设置。默认快捷键留空时，只有列出的应用会触发快捷键。连接中的笔画和按住的键结束后应用新设置。
- **托盘**。关闭设置窗口会收起到托盘。托盘菜单可打开设置、查看状态、启动、停止或退出。

设置窗口会显示当前的 `profiles.toml` 路径。项目内默认读取 `D:/EsTab/profiles.toml`，连接选项保存到 `%LOCALAPPDATA%/EsTab/desktop.toml`。

## 在 Windows 画图验收

1. 打开画图，建一张空白画布，选定画笔并调大笔画尺寸。
2. 在项目目录运行 `./dist/estab-host.exe paint-demo`。
3. 把鼠标放到画布中部，按 `F8`。上方笔画应被擦出一段空隙，下方应恢复书写。演示在擦到一半时模拟松开侧键。

可在独立的 Windows 测试窗口里核对收到的压感数值和三次落笔的工具。运行后切到测试窗口。

```powershell
cargo test -p estab-host win32_pointer_delivery -- --ignored --nocapture
```

## 在本机模拟平板

分别在两个终端运行以下命令。接收端打印压感范围、橡皮切换、前台快捷键和断线收笔。

```powershell
./dist/estab-host.exe serve --dry-run --profiles profiles.toml
./dist/estab-host.exe simulate
```

`profiles.toml` 可指定哪枚 Android 笔键充当橡皮，以及另一枚笔键在各前台应用中的快捷键。`primary`、`secondary` 对应 Android 事件中的两枚侧键。去掉 `default_shortcut` 可以只在已配置的应用中发送快捷键。

## USB 连接平板

安装 `dist/estab-diagnostic.apk`，打开界面后点击「显示日志」。分别测试轻重笔画、两键在悬停和落笔时的按下与松开，以及按住各键点屏时的 MIUI 行为。使用「复制日志」导出记录。

要测试 USB，先开启 USB 调试并授权电脑，再运行以下命令。

```powershell
adb reverse tcp:27183 tcp:27183
./dist/estab-host.exe serve --profiles profiles.toml
```

在平板 App 选择「USB」，保持端口 `27183` 并点击「连接」。有多台 ADB 设备时，用 `adb devices -l` 找到 `elish` 平板，再把 `adb reverse` 改为 `adb -s <平板序列号> reverse`。USB 和本机模拟共用 Windows 回环监听。

小米平板 5 Pro 上，诊断版把 `Xiaomi Smart Pen` 输入设备的 `Page Up` 合并为 `primary`，`Page Down` 合并为 `secondary`。默认 `primary` 是橡皮键，可在配置文件里交换。对应的按键日志带 `XiaomiSmartPen` 标记。

MIUI 13 实测时，两枚侧键可以从悬停前一直按住到抬笔，普通 APK 可同时采集笔尖和按键。按住侧键落笔时，未出现速记或截图。测试副键快捷键时，请先把笔尖悬停在绘写区，再按下副键。

## Wi-Fi 连接平板

让平板和 Windows 电脑接入同一个局域网。电脑可以通过网线接入。使用 `dist` 目录中的 Windows 接收器和 Android APK。

### 平板主动连接电脑

在项目目录运行下面的命令，把示例地址换成电脑当前的局域网 IPv4 地址。若 Windows 弹出防火墙提示，允许 EsTab 使用专用网络。

```powershell
./dist/estab-host.exe serve --profiles profiles.toml --wifi 192.168.1.10:27183
```

在平板选「Wi-Fi 连接电脑」，输入电脑 IP 或从旁边的下拉菜单选择历史地址。填写终端显示的 6 位数字 PIN 后点击「连接」。成功连接的 IP 会保存到历史。首次成功后 App 会保存连接凭据，下次可以把 PIN 留空。旧版保存过的配对也可直接重连。

### Windows 主动连接平板

平板选「Wi-Fi 等待电脑」时，App 会显示自己的 Wi-Fi IP。在 Windows 运行下面的命令，把示例地址换成这个平板 IP。

```powershell
./dist/estab-host.exe serve --profiles profiles.toml --tablet 192.168.1.20:27183
```

在平板填入终端显示的 6 位 PIN，点击「等待连接」。这种连接方向适用于 Windows 入站连接超时的网络。

PIN 用于首次配对。终端提示 PIN 已更新时，输入最新显示的六位数字。Wi-Fi 笔数据在配对通过后经 TLS 1.3 传输。Windows 同时接收一个输入会话。在一端显示断开后，可以使用记住的设置重新连接。Windows 约四秒收不到采样或心跳时会结束当前笔画。

## 安卓笔设置

在平板点「笔设置」，填入要作为满程的原始 `p` 值，可从日志中查看。设为 `0.70` 时，`0.35` 约为半程，达到 `0.70` 即发送满程压感。点「恢复默认压感」可回到系统量程。

「倾角与倾斜方向」由一个开关一起控制，默认关闭。开启时请使用 Windows 接收器 0.3.5 或更新版。点「保存」后，下一笔按新设置发送。两个选项都保存在平板上。搭配旧版接收器时请将开关保持关闭。

## 构建

```powershell
cargo test --workspace
cargo build --release -p estab-host --bins
$env:ANDROID_HOME = Join-Path $env:LOCALAPPDATA 'Android\Sdk'
./android/gradlew.bat -p android :app:assembleDebug
```

Gradle 输出 `android/app/build/outputs/apk/debug/app-debug.apk`。APK 最低支持 Android 12。

## TCP 消息

会话以 `EST`、协议版本 `1`、采集区宽和高开始。宽高各占两个字节。数据采用小端序，首字节是包类型。类型 `0` 固定 16 字节，依次保存状态位、X、Y、压感和 Android 事件的单调时钟毫秒数。X、Y 和压感各占两个字节，归一化到 `0–65535`。时钟占八个字节。状态位从低到高表示感应范围、接触、主侧键、副侧键。类型 `1` 是 16 字节的心跳，剩余字节全零。类型 `2` 以相同的 16 字节布局开头，追加两个 16 位字段，分别是无符号倾角和有符号倾斜方向，单位为百分之一度。新版接收器允许不同类型的数据包交替发送。断开或读超时会结束当前笔画。
