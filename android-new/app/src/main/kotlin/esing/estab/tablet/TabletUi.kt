package esing.estab.tablet

import android.content.ClipData
import android.content.ClipboardManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

@Composable
internal fun EsTabTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = darkColorScheme(
            primary = colorResource(R.color.accent),
            onPrimary = Color(0xFF10284A),
            primaryContainer = Color(0xFF293C55),
            onPrimaryContainer = Color(0xFFCFE4FF),
            background = colorResource(R.color.window_background),
            onBackground = Color(0xFFE2E7EF),
            surface = colorResource(R.color.panel_background),
            onSurface = Color(0xFFE2E7EF),
            surfaceVariant = Color(0xFF2B323E),
            onSurfaceVariant = Color(0xFFAFB9C8),
            outline = Color(0xFF67778D),
            outlineVariant = Color(0xFF434B58),
            error = Color(0xFFFFB4A8),
            onError = Color(0xFF531F17),
            errorContainer = Color(0xFF582D27),
            onErrorContainer = Color(0xFFFFDAD3),
        ),
        shapes = Shapes(
            extraSmall = RoundedCornerShape(5.dp),
            small = RoundedCornerShape(8.dp),
            medium = RoundedCornerShape(12.dp),
            large = RoundedCornerShape(16.dp),
        ),
        content = content,
    )
}

private enum class Panel { CONNECTION, PEN }

@Composable
internal fun TabletToolbar(session: TabletSession, toggleDiagnostics: () -> Unit) {
    var panel by remember { mutableStateOf<Panel?>(null) }
    val status = session.status
    val reconnect = session.canReconnect
    val lastTarget = when (session.lastMode) {
        LinkMode.WIFI_CONNECT -> session.wifiHost
        LinkMode.WIFI_WAIT -> "Wi-Fi · 等待电脑"
        LinkMode.USB -> "USB"
        null -> ""
    }
    BackHandler(session.diagnosticsVisible && panel == null, onBack = toggleDiagnostics)

    val actions: @Composable RowScope.() -> Unit = {
        if (reconnect && !status.phase.active) {
            TextButton(onClick = { panel = Panel.CONNECTION }) { Text("连接设置", maxLines = 1) }
        }
        TextButton(onClick = { panel = Panel.PEN }) { Text("笔设置", maxLines = 1) }
        TextButton(onClick = toggleDiagnostics) {
            Text(if (session.diagnosticsVisible) "关闭诊断" else "诊断", maxLines = 1)
        }
        Button(
            onClick = {
                when {
                    status.phase.active -> session.disconnect()
                    reconnect -> session.reconnect()
                    else -> panel = Panel.CONNECTION
                }
            },
            shape = MaterialTheme.shapes.small,
        ) {
            val action = when (status.phase) {
                LinkPhase.CONNECTED -> "断开"
                LinkPhase.CONNECTING, LinkPhase.WAITING -> "取消连接"
                else -> if (reconnect) "重连" else "连接电脑"
            }
            Text(action, maxLines = 1)
        }
    }

    Surface(color = MaterialTheme.colorScheme.background) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val compact = maxWidth.value < 650 * LocalDensity.current.fontScale.coerceAtLeast(1f)
            if (compact) {
                Column {
                    Row(
                        Modifier.fillMaxWidth().height(52.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Brand()
                        ConnectionIndicator(status, lastTarget, Modifier.weight(1f))
                    }
                    Row(
                        Modifier.fillMaxWidth().height(52.dp).horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        content = actions,
                    )
                }
            } else {
                Row(
                    Modifier.fillMaxWidth().height(64.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Brand()
                    ConnectionIndicator(status, lastTarget, Modifier.weight(1f))
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        content = actions,
                    )
                }
            }
        }
    }

    when (panel) {
        Panel.CONNECTION -> ConnectionDialog(session, onClose = { panel = null })
        Panel.PEN -> PenSettingsDialog(session, onClose = { panel = null })
        null -> Unit
    }
}

@Composable
private fun Brand() {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(
            Modifier.size(38.dp).background(
                colorResource(R.color.launcher_background),
                MaterialTheme.shapes.small,
            ),
            contentAlignment = Alignment.Center,
        ) {
            Image(painterResource(R.drawable.ic_launcher_foreground), contentDescription = null)
        }
        Text("EsTab", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun ConnectionIndicator(status: LinkStatus, lastTarget: String, modifier: Modifier) {
    val (label, color) = when (status.phase) {
        LinkPhase.IDLE -> "未连接" to MaterialTheme.colorScheme.onSurfaceVariant
        LinkPhase.CONNECTING -> "正在连接" to MaterialTheme.colorScheme.primary
        LinkPhase.WAITING -> "等待电脑" to MaterialTheme.colorScheme.primary
        LinkPhase.CONNECTED -> "已连接" to Color(0xFF9BD8BE)
        LinkPhase.FAILED -> "连接中断" to MaterialTheme.colorScheme.error
    }
    Column(modifier) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Box(Modifier.size(7.dp).background(color, CircleShape))
            Text(label, color = color, style = MaterialTheme.typography.labelLarge, maxLines = 1)
        }
        val detail = if (status.phase == LinkPhase.IDLE && lastTarget.isNotEmpty()) {
            "上次连接 · $lastTarget"
        } else {
            status.detail
        }
        Text(
            detail,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
            overflow = TextOverflow.Ellipsis,
            maxLines = 1,
        )
    }
}

@Composable
internal fun DiagnosticsPanel(session: TabletSession) {
    if (!session.diagnosticsVisible) return
    val clipboard = LocalContext.current.getSystemService(ClipboardManager::class.java)
    var lines by remember { mutableStateOf(session.logSnapshot()) }
    val listState = rememberLazyListState()
    LaunchedEffect(session) {
        while (true) {
            delay(160)
            lines = session.logSnapshot()
        }
    }
    LaunchedEffect(lines) {
        if (lines.isNotEmpty()) listState.scrollToItem(lines.lastIndex)
    }

    Surface(
        modifier = Modifier.padding(8.dp).widthIn(max = 570.dp).fillMaxWidth().height(188.dp),
        shape = MaterialTheme.shapes.medium,
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(horizontal = 12.dp)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text("笔事件", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
                TextButton(
                    enabled = lines.isNotEmpty(),
                    onClick = {
                        val text = session.logSnapshot().joinToString("\n")
                        clipboard.setPrimaryClip(ClipData.newPlainText("EsTab 笔事件", text))
                    },
                ) { Text("复制日志") }
                TextButton(
                    enabled = lines.isNotEmpty(),
                    onClick = {
                        session.clearLog()
                        lines = emptyList()
                    },
                ) { Text("清空") }
            }
            if (lines.isEmpty()) {
                Text(
                    "在绘写区悬停、落笔或按侧键查看事件。",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
            } else {
                LazyColumn(
                    modifier = Modifier.fillMaxWidth().weight(1f).padding(bottom = 10.dp),
                    state = listState,
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    items(lines) { line ->
                        Text(
                            line,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.bodySmall,
                            fontFamily = FontFamily.Monospace,
                        )
                    }
                }
            }
        }
    }
}
