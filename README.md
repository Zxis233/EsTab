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

## 平板到手后

安装 `dist/estab-diagnostic.apk`，打开界面后直接观察日志。分别测试轻重笔画、两键在悬停和落笔时的按下与松开，以及按住各键点屏时的 MIUI 行为。使用「复制日志」导出记录。

要测试 USB，先开启 USB 调试并授权电脑，再运行以下命令。

```powershell
adb reverse tcp:27183 tcp:27183
./dist/estab-host.exe serve --profiles profiles.toml
```

在平板 App 保持 `127.0.0.1:27183` 并点击「连接」。有多台 ADB 设备时，用 `adb devices -l` 找到 `elish` 平板，再把 `adb reverse` 改为 `adb -s <平板序列号> reverse`。PC 端原型监听回环端口，支持本机模拟和 ADB 转发。局域网连接待联调。

小米平板 5 Pro 上，诊断版把 `Xiaomi Smart Pen` 输入设备的 `Page Up` 合并为 `primary`，`Page Down` 合并为 `secondary`。默认 `primary` 是橡皮键，可在配置文件里交换。对应的按键日志带 `XiaomiSmartPen` 标记。

MIUI 13 实测时，两枚侧键可以从悬停前一直按住到抬笔，普通 APK 可同时采集笔尖和按键。按住侧键落笔时，未出现速记或截图。测试副键快捷键时，请先把笔尖悬停在绘写区，再按下副键。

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
