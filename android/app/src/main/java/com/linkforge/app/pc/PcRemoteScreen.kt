package com.linkforge.app.pc

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.linkforge.app.R
import kotlinx.coroutines.delay
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * The PC screen on the phone.
 *
 * One finger taps and drags like a touchscreen; two fingers scroll with the
 * wheel, a two-finger tap is the right button and a pinch zooms. The toolbar
 * opens the Android keyboard, the shortcuts menu and the zoom controls.
 */
@Composable
fun PcRemoteScreen(viewModel: PcRemoteViewModel, onClose: () -> Unit) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val frame by viewModel.frame.collectAsStateWithLifecycle()

    LifecycleEventEffect(Lifecycle.Event.ON_START) { viewModel.start() }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { viewModel.stop() }

    var zoom by remember { mutableStateOf(PcViewMath.View()) }
    var panMode by remember { mutableStateOf(false) }
    var keyboardOpen by remember { mutableStateOf(false) }
    var keyboardView by remember { mutableStateOf<PcKeyboardView?>(null) }
    var canvasSize by remember { mutableStateOf(IntSize.Zero) }
    var showHint by remember { mutableStateOf(true) }

    val streaming = state is PcRemoteState.Streaming
    LaunchedEffect(streaming) {
        if (streaming) {
            zoom = PcViewMath.View()
            panMode = false
            showHint = true
            delay(8000)
            showHint = false
        } else {
            keyboardOpen = false
            keyboardView?.closeKeyboard()
        }
    }

    fun toggleKeyboard() {
        val next = !keyboardOpen
        keyboardOpen = next
        val view = keyboardView
        if (view != null) {
            if (next) view.openKeyboard() else view.closeKeyboard()
        }
    }

    Surface(modifier = Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Box(modifier = Modifier.fillMaxSize().safeDrawingPadding().imePadding()) {
            val current = state
            if (current is PcRemoteState.Streaming) {
                val visible = frame
                val bitmap = visible?.bitmap
                val fit = if (bitmap != null && canvasSize.width > 0 && canvasSize.height > 0) {
                    PcViewMath.fit(
                        canvasSize.width.toFloat(),
                        canvasSize.height.toFloat(),
                        bitmap.width.toFloat(),
                        bitmap.height.toFloat(),
                    )
                } else {
                    PcViewMath.Fit(0f, 0f, 0f, 0f)
                }
                Column(modifier = Modifier.fillMaxSize()) {
                    PcTopBar(onClose = {
                        viewModel.stop()
                        onClose()
                    })
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .weight(1f)
                            .background(Color.Black)
                            .clipToBounds(),
                    ) {
                        if (visible != null) {
                            PcCanvas(
                                frame = visible,
                                fit = fit,
                                view = zoom,
                                panMode = panMode,
                                viewModel = viewModel,
                                onView = { next ->
                                    zoom = next
                                    if (next.scale <= 1.01f) {
                                        panMode = false
                                    }
                                },
                                onSize = { canvasSize = it },
                            )
                        } else {
                            Text(
                                text = stringResource(R.string.pc_connecting),
                                color = Color.White,
                                style = MaterialTheme.typography.bodyMedium,
                                modifier = Modifier.align(Alignment.Center),
                            )
                        }
                    }
                    if (showHint) {
                        Text(
                            text = stringResource(R.string.pc_hint),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            textAlign = TextAlign.Center,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 4.dp),
                        )
                    }
                    PcControls(
                        keyboardOpen = keyboardOpen,
                        onKeyboard = ::toggleKeyboard,
                        onCombo = { combo -> viewModel.shortcut(combo) },
                        panMode = panMode,
                        onPanMode = { panMode = !panMode },
                        zoom = zoom,
                        onZoomIn = {
                            zoom = PcViewMath.zoom(
                                zoom,
                                fit,
                                1.35f,
                                canvasSize.width / 2f,
                                canvasSize.height / 2f,
                            )
                        },
                        onZoomOut = {
                            zoom = PcViewMath.zoom(
                                zoom,
                                fit,
                                1f / 1.35f,
                                canvasSize.width / 2f,
                                canvasSize.height / 2f,
                            )
                            if (zoom.scale <= 1.01f) {
                                panMode = false
                            }
                        },
                        onZoomReset = {
                            zoom = PcViewMath.View()
                            panMode = false
                        },
                    )
                }
            } else {
                PcStatusPanel(
                    state = current,
                    onRetry = viewModel::restart,
                    onClose = {
                        viewModel.stop()
                        onClose()
                    },
                )
            }
            AndroidView(
                factory = { context ->
                    PcKeyboardView(context).also { view ->
                        view.onText = { text -> viewModel.text(text) }
                        view.onKey = { key, down -> viewModel.key(key, down, 0) }
                        view.onShortcut = { combo -> viewModel.shortcut(combo) }
                        keyboardView = view
                    }
                },
                modifier = Modifier.size(1.dp).align(Alignment.BottomStart),
            )
        }
    }
}

@Composable
private fun PcTopBar(onClose: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surface)
            .padding(horizontal = 12.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = stringResource(R.string.pc_title),
            style = MaterialTheme.typography.titleMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        TextButton(onClick = onClose, modifier = Modifier.height(44.dp)) {
            Text(stringResource(R.string.close))
        }
    }
}

@Composable
private fun PcCanvas(
    frame: PcRemoteFrame,
    fit: PcViewMath.Fit,
    view: PcViewMath.View,
    panMode: Boolean,
    viewModel: PcRemoteViewModel,
    onView: (PcViewMath.View) -> Unit,
    onSize: (IntSize) -> Unit,
) {
    val scrollStep = with(LocalDensity.current) { 48.dp.toPx() }
    val slop = LocalViewConfiguration.current.touchSlop
    val latestFit by rememberUpdatedState(fit)
    val latestView by rememberUpdatedState(view)
    val latestPan by rememberUpdatedState(panMode)
    Canvas(
        modifier = Modifier
            .fillMaxSize()
            .onSizeChanged(onSize)
            .pointerInput(Unit) {
                awaitEachGesture {
                    trackPcGesture(
                        viewModel = viewModel,
                        fit = { latestFit },
                        view = { latestView },
                        panMode = { latestPan },
                        onView = onView,
                        scrollStepPx = scrollStep,
                        slop = slop,
                    )
                }
            },
    ) {
        val bitmap = frame.bitmap
        val dest = PcViewMath.destination(fit, view)
        drawImage(
            image = bitmap,
            srcOffset = IntOffset.Zero,
            srcSize = IntSize(bitmap.width, bitmap.height),
            dstOffset = IntOffset(dest.left.roundToInt(), dest.top.roundToInt()),
            dstSize = IntSize(
                dest.width.roundToInt().coerceAtLeast(1),
                dest.height.roundToInt().coerceAtLeast(1),
            ),
            filterQuality = FilterQuality.Low,
        )
    }
}

@Composable
private fun PcControls(
    keyboardOpen: Boolean,
    onKeyboard: () -> Unit,
    onCombo: (String) -> Unit,
    panMode: Boolean,
    onPanMode: () -> Unit,
    zoom: PcViewMath.View,
    onZoomIn: () -> Unit,
    onZoomOut: () -> Unit,
    onZoomReset: () -> Unit,
) {
    var combosOpen by remember { mutableStateOf(false) }
    // Two rows: all controls stay on screen even with "Sposta" on a narrow
    // phone, so zooming in twice needs no sideways scrolling.
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surface)
            .padding(horizontal = 8.dp, vertical = 6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ToolButton(
                text = stringResource(R.string.pc_keyboard),
                active = keyboardOpen,
                onClick = onKeyboard,
            )
            Box {
                ToolButton(
                    text = stringResource(R.string.pc_combos) + " \u25BE",
                    active = combosOpen,
                    onClick = { combosOpen = true },
                )
                DropdownMenu(expanded = combosOpen, onDismissRequest = { combosOpen = false }) {
                    PcCombos.all.forEach { combo ->
                        DropdownMenuItem(
                            text = {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text(
                                        text = combo.keys,
                                        style = MaterialTheme.typography.labelLarge,
                                        modifier = Modifier.widthIn(min = 112.dp),
                                    )
                                    Spacer(Modifier.width(12.dp))
                                    Text(
                                        text = stringResource(combo.label),
                                        style = MaterialTheme.typography.bodyMedium,
                                    )
                                }
                            },
                            onClick = {
                                combosOpen = false
                                onCombo(combo.combo)
                            },
                        )
                    }
                }
            }
            if (zoom.scale > 1.01f) {
                ToolButton(
                    text = stringResource(R.string.pc_pan),
                    active = panMode,
                    onClick = onPanMode,
                )
            }
        }
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ToolButton(
                text = "\u2212",
                description = stringResource(R.string.pc_zoom_out),
                onClick = onZoomOut,
            )
            ToolButton(
                text = "${(zoom.scale * 100f).roundToInt()}%",
                description = stringResource(R.string.pc_zoom_reset),
                onClick = onZoomReset,
            )
            ToolButton(
                text = "+",
                description = stringResource(R.string.pc_zoom_in),
                onClick = onZoomIn,
            )
        }
    }
}

@Composable
private fun ToolButton(
    text: String,
    description: String? = null,
    active: Boolean = false,
    onClick: () -> Unit,
) {
    val modifier = Modifier
        .height(44.dp)
        .then(
            if (description != null) {
                Modifier.semantics { contentDescription = description }
            } else {
                Modifier
            },
        )
    val padding = PaddingValues(horizontal = 14.dp, vertical = 0.dp)
    if (active) {
        Button(onClick = onClick, modifier = modifier, contentPadding = padding) {
            Text(text, maxLines = 1)
        }
    } else {
        OutlinedButton(onClick = onClick, modifier = modifier, contentPadding = padding) {
            Text(text, maxLines = 1)
        }
    }
}

@Composable
private fun PcStatusPanel(state: PcRemoteState, onRetry: () -> Unit, onClose: () -> Unit) {
    Column(
        modifier = Modifier.fillMaxSize().padding(24.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        when (state) {
            PcRemoteState.Starting -> {
                CircularProgressIndicator()
                Spacer(Modifier.height(16.dp))
                Text(
                    text = stringResource(R.string.pc_connecting),
                    style = MaterialTheme.typography.titleMedium,
                    textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    text = stringResource(R.string.pc_connecting_body),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(24.dp))
                OutlinedButton(onClick = onClose, modifier = Modifier.fillMaxWidth().height(52.dp)) {
                    Text(stringResource(R.string.close))
                }
            }
            is PcRemoteState.Failed -> {
                Text(
                    text = stringResource(R.string.pc_failed_title),
                    style = MaterialTheme.typography.headlineSmall,
                    textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    text = state.message,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(24.dp))
                Button(onClick = onRetry, modifier = Modifier.fillMaxWidth().height(52.dp)) {
                    Text(stringResource(R.string.pc_retry))
                }
                Spacer(Modifier.height(10.dp))
                OutlinedButton(onClick = onClose, modifier = Modifier.fillMaxWidth().height(52.dp)) {
                    Text(stringResource(R.string.close))
                }
            }
            PcRemoteState.Ended, PcRemoteState.Idle -> {
                Text(
                    text = stringResource(R.string.pc_ended_title),
                    style = MaterialTheme.typography.headlineSmall,
                    textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    text = stringResource(R.string.pc_ended),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(24.dp))
                if (state is PcRemoteState.Ended) {
                    Button(onClick = onRetry, modifier = Modifier.fillMaxWidth().height(52.dp)) {
                        Text(stringResource(R.string.pc_retry))
                    }
                    Spacer(Modifier.height(10.dp))
                }
                OutlinedButton(onClick = onClose, modifier = Modifier.fillMaxWidth().height(52.dp)) {
                    Text(stringResource(R.string.close))
                }
            }
            is PcRemoteState.Streaming -> Unit
        }
    }
}

private enum class GestureMode { Undecided, Drag, Pan, TwoFinger, Ignored }

/**
 * Turns touches on the picture into PC input or view changes.
 *
 * - tap: left click
 * - drag: left button held while moving (or pan while "Sposta" is on)
 * - two-finger drag: mouse wheel
 * - two-finger tap: right click
 * - pinch: zoom around the fingers; moving both fingers also pans
 */
private suspend fun AwaitPointerEventScope.trackPcGesture(
    viewModel: PcRemoteViewModel,
    fit: () -> PcViewMath.Fit,
    view: () -> PcViewMath.View,
    panMode: () -> Boolean,
    onView: (PcViewMath.View) -> Unit,
    scrollStepPx: Float,
    slop: Float,
) {
    val first = awaitFirstDown(requireUnconsumed = false)
    val positions = LinkedHashMap<PointerId, Offset>()
    positions[first.id] = first.position
    val startSingle = first.position
    var lastSingle = first.position
    var mode = GestureMode.Undecided
    var wheelRemainder = 0f
    var startCentroid = Offset.Zero
    var lastCentroid = Offset.Zero
    var startDistance = 0f
    var lastDistance = 0f
    var movedTwo = false
    var pinching = false
    var remainingTapStart: Offset? = null

    fun pictureAt(point: Offset): Pair<Float, Float>? =
        PcViewMath.toPicture(point.x, point.y, fit(), view())

    fun click(point: Offset) {
        val spot = pictureAt(point) ?: return
        viewModel.pointerButton(spot.first, spot.second, 1, true)
        viewModel.pointerButton(spot.first, spot.second, 1, false)
    }

    // The last place of the drag on the picture. The release uses it even
    // when the picture moved or disappeared meanwhile.
    var dragSpot: Pair<Float, Float>? = null

    fun releaseDrag() {
        val spot = dragSpot ?: return
        dragSpot = null
        viewModel.pointerButton(spot.first, spot.second, 1, false)
    }

    fun rightButton(point: Offset) {
        val spot = pictureAt(point) ?: return
        viewModel.pointerButton(spot.first, spot.second, 2, true)
        viewModel.pointerButton(spot.first, spot.second, 2, false)
    }

    try {
        while (true) {
            val event = awaitPointerEvent()
            for (change in event.changes) {
                if (change.pressed) {
                    positions[change.id] = change.position
                } else {
                    positions.remove(change.id)
                }
            }
            if (positions.isEmpty()) {
                when (mode) {
                    GestureMode.Undecided -> click(startSingle)
                    GestureMode.Drag -> releaseDrag()
                    GestureMode.TwoFinger -> if (!movedTwo) rightButton(lastCentroid)
                    GestureMode.Pan, GestureMode.Ignored -> Unit
                }
                break
            }
            if (positions.size >= 2) {
                if (mode != GestureMode.TwoFinger || remainingTapStart != null) {
                    releaseDrag()
                    val points = positions.values.toList()
                    startCentroid = midpoint(points[0], points[1])
                    lastCentroid = startCentroid
                    startDistance = distance(points[0], points[1])
                    lastDistance = startDistance
                    movedTwo = false
                    pinching = false
                    wheelRemainder = 0f
                    remainingTapStart = null
                    mode = GestureMode.TwoFinger
                } else {
                    val points = positions.values.toList()
                    val centroid = midpoint(points[0], points[1])
                    val apart = distance(points[0], points[1])
                    if (!pinching && startDistance > 2f &&
                        abs(apart - startDistance) > maxOf(slop, startDistance * 0.12f)
                    ) {
                        pinching = true
                    }
                    if (pinching) {
                        if (lastDistance > 1f && apart > 1f) {
                            var next = PcViewMath.zoom(
                                view(),
                                fit(),
                                apart / lastDistance,
                                centroid.x,
                                centroid.y,
                            )
                            val delta = centroid - lastCentroid
                            next = PcViewMath.pan(next, fit(), delta.x, delta.y)
                            onView(next)
                        }
                        movedTwo = true
                    } else if ((centroid - startCentroid).getDistance() > slop) {
                        movedTwo = true
                        wheelRemainder += PcViewMath.wheelNotches(
                            centroid.y - lastCentroid.y,
                            scrollStepPx,
                        )
                        val whole = wheelRemainder.toInt()
                        if (whole != 0) {
                            wheelRemainder -= whole
                            val spot = pictureAt(centroid) ?: pictureAt(startCentroid)
                            if (spot != null) {
                                viewModel.wheel(spot.first, spot.second, whole.toFloat())
                            }
                        }
                    }
                    lastCentroid = centroid
                    lastDistance = apart
                }
                continue
            }
            // One finger is down.
            val only = positions.values.first()
            when (mode) {
                GestureMode.Undecided -> {
                    if ((only - startSingle).getDistance() > slop) {
                        lastSingle = only
                        if (panMode() && view().scale > 1.01f) {
                            mode = GestureMode.Pan
                        } else {
                            val start = pictureAt(startSingle)
                            if (start != null) {
                                dragSpot = start
                                viewModel.pointerButton(start.first, start.second, 1, true)
                                mode = GestureMode.Drag
                                val spot = pictureAt(only)
                                if (spot != null) {
                                    dragSpot = spot
                                    viewModel.pointerMove(spot.first, spot.second)
                                }
                            } else {
                                mode = GestureMode.Ignored
                            }
                        }
                    }
                }
                GestureMode.Drag -> {
                    // Keep dragSpot on the picture: if the finger slides off it,
                    // the release still goes to a valid point and the left button
                    // cannot stay pressed on the PC.
                    val spot = pictureAt(only)
                    if (spot != null) {
                        dragSpot = spot
                        viewModel.pointerMove(spot.first, spot.second)
                    }
                }
                GestureMode.Pan -> {
                    val delta = only - lastSingle
                    onView(PcViewMath.pan(view(), fit(), delta.x, delta.y))
                    lastSingle = only
                }
                GestureMode.TwoFinger -> {
                    // One finger left: a two-finger tap still counts when the
                    // remaining finger lifts without moving.
                    val tapStart = remainingTapStart
                    if (tapStart == null) {
                        remainingTapStart = only
                    } else if ((only - tapStart).getDistance() > slop) {
                        movedTwo = true
                    }
                }
                GestureMode.Ignored -> Unit
            }
        }
    } finally {
        // Home, a call or a rotation cancels the gesture with the finger down.
        releaseDrag()
    }
}

private fun midpoint(a: Offset, b: Offset): Offset = Offset((a.x + b.x) / 2f, (a.y + b.y) / 2f)

private fun distance(a: Offset, b: Offset): Float = (a - b).getDistance()
