# EsTab

用小米平板 5 Pro 作为 Windows 11 的无屏数位板。Windows 接收器使用 Rust，Android 诊断版用原生 View 采集笔事件。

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

安装 `dist/estab-diagnostic.apk`，打开界面后直接观察日志。分别测试轻重笔画、两键在悬停和落笔时的按下与松开，以及按住各键点屏时的 MIUI 行为。使用「复制日志」导出记录。

要测试 USB，先开启 USB 调试并授权电脑，再运行以下命令。

```powershell
adb reverse tcp:27183 tcp:27183
./dist/estab-host.exe serve --profiles profiles.toml
```

在平板 App 选择「USB」，保持端口 `27183` 并点击「连接」。有多台 ADB 设备时，用 `adb devices -l` 找到 `elish` 平板，再把 `adb reverse` 改为 `adb -s <平板序列号> reverse`。USB 和本机模拟共用 Windows 回环监听。

小米平板 5 Pro 上，诊断版把 `Xiaomi Smart Pen` 输入设备的 `Page Up` 合并为 `primary`，`Page Down` 合并为 `secondary`。默认 `primary` 是橡皮键，可在配置文件里交换。对应的按键日志带 `XiaomiSmartPen` 标记。

MIUI 13 实测时，两枚侧键可以从悬停前一直按住到抬笔，普通 APK 可同时采集笔尖和按键。按住侧键落笔时，未出现速记或截图。测试副键快捷键时，请先把笔尖悬停在绘写区，再按下副键。

## Wi-Fi 连接平板

让平板和 Windows 电脑接入同一个局域网。电脑可以通过网线接入。安装同版本的 Windows 接收器和 APK。

### 平板主动连接电脑

在项目目录运行下面的命令，把示例地址换成电脑当前的局域网 IPv4 地址。若 Windows 弹出防火墙提示，允许 EsTab 使用专用网络。

```powershell
./dist/estab-host.exe serve --profiles profiles.toml --wifi 192.168.1.10:27183
```

在平板选「Wi-Fi 连接电脑」，填电脑 IP 和终端显示的 6 位数字 PIN，点击「连接」。首次成功后 App 会保存连接凭据，下次可以把 PIN 留空。旧版保存过的配对也可直接重连。

### Windows 主动连接平板

平板选「Wi-Fi 等待电脑」时，App 会显示自己的 Wi-Fi IP。在 Windows 运行下面的命令，把示例地址换成这个平板 IP。

```powershell
./dist/estab-host.exe serve --profiles profiles.toml --tablet 192.168.1.20:27183
```

在平板填入终端显示的 6 位 PIN，点击「等待连接」。这种连接方向适用于 Windows 入站连接超时的网络。

PIN 用于首次配对。终端提示 PIN 已更新时，输入最新显示的六位数字。Wi-Fi 笔数据在配对通过后经 TLS 1.3 传输。Windows 同时接收一个输入会话。在一端显示断开后，可以使用记住的设置重新连接。Windows 约四秒收不到采样或心跳时会结束当前笔画。

## 构建

```powershell
cargo test --workspace
cargo build --release -p estab-host
$env:ANDROID_HOME = Join-Path $env:LOCALAPPDATA 'Android\Sdk'
./android/gradlew.bat -p android :app:assembleDebug
```

Gradle 输出 `android/app/build/outputs/apk/debug/app-debug.apk`。APK 最低支持 Android 12。

## TCP 消息

会话以 `EST`、协议版本 `1`、采集区宽和高开始。宽高各占两个字节。随后每个包固定 16 字节，采用小端序。首字节是包类型。类型 `0` 依次保存状态位、X、Y、压感和 Android 事件的单调时钟毫秒数。X、Y 和压感各占两个字节，归一化到 `0–65535`。时钟占八个字节。状态位从低到高表示感应范围、接触、主侧键、副侧键。类型 `1` 是心跳，剩余字节全零。断开或读超时会结束当前笔画。
