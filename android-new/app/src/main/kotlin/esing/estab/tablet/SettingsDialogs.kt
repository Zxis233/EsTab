package esing.estab.tablet

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.delay

@Composable
internal fun ConnectionDialog(session: TabletSession, onClose: () -> Unit) {
    var mode by remember { mutableStateOf(session.lastMode ?: LinkMode.WIFI_CONNECT) }
    var host by remember { mutableStateOf(session.wifiHost) }
    var port by remember { mutableStateOf(session.port(mode).toString()) }
    var pin by remember { mutableStateOf("") }
    var editPort by remember { mutableStateOf(false) }
    var showHistory by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val history = remember { session.hostHistory() }
    var localAddress by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(mode) {
        if (mode != LinkMode.WIFI_WAIT) return@LaunchedEffect
        while (true) {
            localAddress = session.wifiAddress()
            delay(1000)
        }
    }

    SettingsDialog(
        title = "连接电脑",
        confirmLabel = if (mode == LinkMode.WIFI_WAIT) "开始等待" else "连接",
        onClose = onClose,
        onConfirm = {
            error = session.connect(mode, host, port, pin)
            if (error == null) onClose()
        },
    ) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (item in LinkMode.entries) {
                FilterChip(
                    selected = mode == item,
                    onClick = {
                        if (mode.usesWifi != item.usesWifi) port = session.port(item).toString()
                        mode = item
                        error = null
                    },
                    label = { Text(if (item.usesWifi) "Wi-Fi · ${item.title}" else item.title) },
                )
            }
        }
        when (mode) {
            LinkMode.WIFI_CONNECT -> {
                Hint("让平板和电脑接入同一局域网，在电脑端启动 Wi-Fi 接收器。")
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(
                        value = host,
                        onValueChange = {
                            host = it
                            error = null
                        },
                        modifier = Modifier.weight(1f),
                        label = { Text("电脑局域网 IP") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Done),
                    )
                    if (history.isNotEmpty()) {
                        Box {
                            TextButton(onClick = { showHistory = true }) { Text("历史 IP") }
                            DropdownMenu(expanded = showHistory, onDismissRequest = { showHistory = false }) {
                                for (address in history) {
                                    DropdownMenuItem(
                                        text = { Text(address, fontFamily = FontFamily.Monospace) },
                                        onClick = {
                                            host = address
                                            error = null
                                            showHistory = false
                                        },
                                    )
                                }
                            }
                        }
                    }
                }
            }

            LinkMode.WIFI_WAIT -> {
                Hint("在电脑端选择主动连接平板，并填写下方 IP。")
                Text(
                    localAddress ?: "平板暂无 Wi-Fi IP",
                    style = MaterialTheme.typography.titleMedium,
                    fontFamily = FontFamily.Monospace,
                )
            }

            LinkMode.USB -> Hint("开启平板的 USB 调试并授权这台电脑，然后在电脑端启动 USB 接收器。")
        }

        if (mode.usesWifi) {
            OutlinedTextField(
                value = pin,
                onValueChange = {
                    pin = it.filter { digit -> digit in '0'..'9' }.take(6)
                    error = null
                },
                modifier = Modifier.fillMaxWidth(),
                label = { Text("6 位配对 PIN") },
                supportingText = {
                    Hint(if (session.hasWifiCredential) "已保存配对，重连可留空。" else "填写电脑端显示的 PIN。")
                },
                singleLine = true,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(
                    keyboardType = KeyboardType.NumberPassword,
                    imeAction = ImeAction.Done,
                ),
            )
        }

        if (editPort) {
            OutlinedTextField(
                value = port,
                onValueChange = {
                    port = it.filter { digit -> digit in '0'..'9' }.take(5)
                    error = null
                },
                modifier = Modifier.fillMaxWidth(),
                label = { Text("端口") },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
            )
        } else {
            TextButton(onClick = { editPort = true }) { Text("修改端口 · $port") }
        }

        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
}

@Composable
internal fun PenSettingsDialog(session: TabletSession, onClose: () -> Unit) {
    var pressure by remember {
        val maximum = session.fullPressure
        mutableStateOf(if (PressureMapping.isCustomMaximum(maximum)) maximum.toString() else "")
    }
    var angles by remember { mutableStateOf(session.sendAngles) }
    var invalidPressure by remember { mutableStateOf(false) }

    SettingsDialog(
        title = "笔设置",
        confirmLabel = "保存",
        onClose = onClose,
        onConfirm = {
            val text = pressure.trim().replace(',', '.')
            val maximum = text.toFloatOrNull() ?: 0f
            invalidPressure = text.isNotEmpty() && !PressureMapping.isCustomMaximum(maximum)
            if (!invalidPressure) {
                session.savePenSettings(maximum, angles)
                onClose()
            }
        },
    ) {
        OutlinedTextField(
            value = pressure,
            onValueChange = {
                pressure = it
                invalidPressure = false
            },
            modifier = Modifier.fillMaxWidth(),
            label = { Text("满程压感") },
            placeholder = { Text("系统量程") },
            supportingText = {
                if (invalidPressure) Text("请输入大于 0 的数值，例如 0.70。")
                else Hint("例如 0.70 表示原始压感达到 0.70 时输出满程。留空使用系统量程。")
            },
            isError = invalidPressure,
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
        )
        if (pressure.isNotEmpty()) {
            TextButton(
                onClick = {
                    pressure = ""
                    invalidPressure = false
                },
            ) { Text("恢复默认压感") }
        }
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp)
                .toggleable(value = angles, role = Role.Switch, onValueChange = { angles = it }),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text("倾角与倾斜方向", style = MaterialTheme.typography.titleSmall)
                Hint("开启后需要 Windows 接收器 0.3.5 或更新版。")
            }
            Switch(checked = angles, onCheckedChange = null)
        }
    }
}

@Composable
private fun SettingsDialog(
    title: String,
    confirmLabel: String,
    onClose: () -> Unit,
    onConfirm: () -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    Dialog(
        onDismissRequest = onClose,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        Box(
            Modifier.fillMaxSize().safeDrawingPadding().padding(16.dp),
            contentAlignment = Alignment.Center,
        ) {
            Surface(
                modifier = Modifier.widthIn(max = 540.dp).fillMaxWidth(),
                shape = MaterialTheme.shapes.large,
                color = MaterialTheme.colorScheme.surface,
            ) {
                Column(
                    Modifier.verticalScroll(rememberScrollState()).padding(20.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Text(title, style = MaterialTheme.typography.headlineSmall)
                    content()
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                    ) {
                        TextButton(onClick = onClose) { Text("取消") }
                        Button(onClick = onConfirm, shape = MaterialTheme.shapes.small) { Text(confirmLabel) }
                    }
                }
            }
        }
    }
}

@Composable
private fun Hint(text: String) {
    Text(
        text,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodySmall,
    )
}
