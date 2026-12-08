package dev.octara.host

import android.graphics.PixelFormat
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.widget.FrameLayout
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView

/** One Jetpack Compose host supplies native modal chrome for the Activity's child surfaces. */
class OctaraSheets(private val activity: OctaraActivity, parent: FrameLayout) {
    private class Sheet(
        val peer: Long,
        initialHeight: Float,
        val partial: Boolean,
        val handle: Boolean,
        val corner: Float,
    ) {
        var height by mutableFloatStateOf(initialHeight)
    }

    private val sheets = mutableStateListOf<Sheet>()
    private val roots = mutableMapOf<Long, FrameLayout>()

    init {
        val host = ComposeView(activity)
        host.setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
        host.setContent {
            val colors = if (isSystemInDarkTheme()) dynamicDarkColorScheme(activity) else dynamicLightColorScheme(activity)
            MaterialTheme(colorScheme = colors) {
                sheets.forEach { sheet -> key(sheet.peer) { Present(sheet) } }
            }
        }
        // ModalBottomSheet owns its own dialog window, so this host occupies no canvas space.
        parent.addView(host, FrameLayout.LayoutParams(0, 0))
    }

    fun open(peer: Long, height: Float, partial: Boolean, handle: Boolean, corner: Float) {
        if (sheets.none { it.peer == peer }) sheets.add(Sheet(peer, height, partial, handle, corner))
    }

    fun resize(peer: Long, height: Float) {
        sheets.firstOrNull { it.peer == peer }?.height = height
    }

    fun close(peer: Long) {
        sheets.removeAll { it.peer == peer }
    }

    fun root(peer: Long): FrameLayout? = roots[peer]

    @OptIn(ExperimentalMaterial3Api::class)
    @Composable
    private fun Present(sheet: Sheet) {
        val state = rememberModalBottomSheetState(skipPartiallyExpanded = !sheet.partial)
        val screenHeight = LocalConfiguration.current.screenHeightDp
        val height = sheet.height.coerceIn(1f, (screenHeight - 64).coerceAtLeast(1).toFloat())
        val shape = if (sheet.corner >= 0) RoundedCornerShape(topStart = sheet.corner.dp, topEnd = sheet.corner.dp)
            else BottomSheetDefaults.ExpandedShape
        val dragHandle: (@Composable () -> Unit)? = if (sheet.handle) {
            { BottomSheetDefaults.DragHandle() }
        } else {
            null
        }
        DisposableEffect(sheet.peer) {
            onDispose { roots.remove(sheet.peer) }
        }
        ModalBottomSheet(
            onDismissRequest = { activity.dismissSheetFromUser(sheet.peer) },
            sheetState = state,
            shape = shape,
            dragHandle = dragHandle,
            contentWindowInsets = { WindowInsets(0, 0, 0, 0) },
        ) {
            AndroidView(
                modifier = Modifier.fillMaxWidth().height(height.dp),
                factory = {
                    val root = FrameLayout(activity)
                    val canvas = SurfaceView(activity)
                    canvas.holder.setFormat(PixelFormat.OPAQUE)
                    root.addView(canvas, FrameLayout.LayoutParams(-1, -1))
                    roots[sheet.peer] = root
                    activity.installCanvasInput(sheet.peer, root, canvas)
                    canvas.holder.addCallback(object : SurfaceHolder.Callback {
                        override fun surfaceCreated(holder: SurfaceHolder) = Unit

                        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
                            activity.publishSurface(sheet.peer, holder.surface, root, width, height)
                        }

                        override fun surfaceDestroyed(holder: SurfaceHolder) {
                            activity.publishSurface(sheet.peer, null, root, 0, 0)
                        }
                    })
                    root
                },
            )
        }
    }
}
