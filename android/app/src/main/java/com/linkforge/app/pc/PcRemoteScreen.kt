package com.linkforge.app.pc

import android.content.pm.ActivityInfo
import android.os.SystemClock
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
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
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.PopupProperties
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.linkforge.app.R
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The PC screen on the phone.
 *
 * One finger taps and drags like a touchscreen; two fingers scroll with the
 * wheel, a two-finger tap is the right button and a pinch zooms. The toolbar
 * opens the Android keyboard, the shortcuts and the picture settings. In full
 * screen a bubble replaces it. A tap on a text field of the PC zooms to it and
 * opens the keyboard, and the view follows the text while the user types.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PcRemoteScreen(viewModel: PcRemoteViewModel, onClose: () -> Unit) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val frame by viewModel.frame.collectAsStateWithLifecycle()
    val quality by viewModel.quality.collectAsStateWithLifecycle()
    val autoZoom by viewModel.autoZoom.collectAsStateWithLifecycle()

    LifecycleEventEffect(Lifecycle.Event.ON_START) { viewModel.start() }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { viewModel.stop() }

    val scope = rememberCoroutineScope()
    val viewport = remember { PcViewport() }
    val follow = remember { PcFollow() }
    val moves = remember { PcMoves() }
    var fullscreen by rememberSaveable { mutableStateOf(false) }
    var bubbleMenu by remember { mutableStateOf(PcBubbleMenu.Closed) }
    var panMode by remember { mutableStateOf(false) }
    var keyboardView by remember { mutableStateOf<PcKeyboardView?>(null) }
    var showHint by remember { mutableStateOf(true) }
    var toolbarMenu by remember { mutableStateOf(false) }
    val readableLine = with(LocalDensity.current) { 17.dp.toPx() }
    val keyboardOpen = WindowInsets.isImeVisible

    fun stopMoving() {
        moves.job?.cancel()
        moves.job = null
        moves.zoom = null
    }

    /** Move the view for the text, unless a finger is on the picture. */
    fun moveFor(move: PcFollow.Move?) {
        if (move == null) {
            return
        }
        if (moves.touching) {
            if (move is PcFollow.Move.Focus) {
                follow.zoomDropped()
            }
            return
        }
        // The cursor may move while a zoom to it waits or runs: the zoom goes
        // on, to the new place.
        val zoom = moves.zoom
        val next = if (move is PcFollow.Move.Track && zoom != null) zoom.copy(spot = move.spot) else move
        stopMoving()
        moves.zoom = next as? PcFollow.Move.Focus
        moves.job = scope.launch {
            // The second tap of a double click must find the picture in place.
            delay(moves.tappedAt + PcFollow.DOUBLE_TAP_MS - SystemClock.uptimeMillis())
            when (next) {
                is PcFollow.Move.Focus -> {
                    if (!moves.saved) {
                        moves.saved = true
                        moves.before = viewport.camera()
                    }
                    if (next.openKeyboard) {
                        keyboardView?.openKeyboard()
                    }
                    viewport.focusOn(next.spot, readableLine)
                    moves.zoom = null
                }
                is PcFollow.Move.Track -> viewport.followTo(next.spot)
            }
        }
    }

    /** The user chose this view, so the text no longer moves it. */
    fun showByHand(next: PcViewMath.View) {
        stopMoving()
        follow.movedByHand(SystemClock.uptimeMillis())
        moves.saved = false
        viewport.show(next)
        if (!viewport.zoomed) {
            panMode = false
        }
    }

    /** A shortcut can move the text too: paste, undo, select all. */
    fun sendShortcut(combo: String) {
        follow.active(SystemClock.uptimeMillis())
        viewModel.shortcut(combo)
    }

    fun toggleKeyboard() {
        if (keyboardOpen) {
            moves.menuOverKeyboard = false
            keyboardView?.closeKeyboard()
        } else {
            keyboardView?.openKeyboard()
        }
    }

    val streaming = state is PcRemoteState.Streaming
    LaunchedEffect(streaming) {
        stopMoving()
        moves.saved = false
        bubbleMenu = PcBubbleMenu.Closed
        if (streaming) {
            viewport.show(PcViewMath.View())
            panMode = false
            showHint = true
            delay(8000)
            showHint = false
        } else {
            follow.streamEnded()
            moves.menuOverKeyboard = false
            keyboardView?.closeKeyboard()
        }
    }
    LaunchedEffect(autoZoom) {
        follow.enabled = autoZoom
        if (!autoZoom) {
            viewport.letGo()
        }
    }
    LaunchedEffect(viewModel) {
        viewModel.caret.collect { caret ->
            moveFor(follow.caretMoved(caret, SystemClock.uptimeMillis()))
        }
    }
    LaunchedEffect(keyboardOpen) {
        if (keyboardOpen) {
            // Still set when the keyboard is back after a menu: the user did not
            // open it, so the view stays as it is.
            if (!moves.keyboardSeen) {
                moves.keyboardSeen = true
                moveFor(follow.keyboardOpened())
            }
        } else if (moves.keyboardSeen) {
            if (moves.menuOverKeyboard) {
                // Android closed the keyboard with a menu of the toolbar, not the
                // user. This effect starts again as soon as it is back.
                repeat(6) {
                    if (moves.menuOverKeyboard) {
                        keyboardView?.openKeyboard()
                        delay(150)
                    }
                }
            }
            moves.keyboardSeen = false
            val untouched = follow.keyboardClosed()
            viewport.letGo()
            if (untouched && moves.saved && !moves.touching) {
                stopMoving()
                val before = moves.before
                moves.job = scope.launch { viewport.returnTo(before) }
            }
            moves.saved = false
        }
    }
    LaunchedEffect(toolbarMenu) {
        if (toolbarMenu) {
            moves.menuOverKeyboard = keyboardOpen
        } else {
            delay(700)
            moves.menuOverKeyboard = false
        }
    }
    LaunchedEffect(frame?.width, frame?.height) {
        frame?.let { viewport.pictureSize(it.bitmap.width.toFloat(), it.bitmap.height.toFloat()) }
    }

    FullScreen(fullscreen)
    BackHandler(enabled = fullscreen) { fullscreen = false }
    BackHandler(enabled = bubbleMenu != PcBubbleMenu.Closed) { bubbleMenu = PcBubbleMenu.Closed }

    // A phone on its side has no room for the bars above an open keyboard.
    val short = LocalConfiguration.current.screenHeightDp < 480
    val bars = !fullscreen && !(short && keyboardOpen)

    Surface(
        modifier = Modifier.fillMaxSize(),
        color = if (fullscreen && streaming) Color.Black else MaterialTheme.colorScheme.background,
        contentColor = MaterialTheme.colorScheme.onBackground,
    ) {
        val current = state
        // In full screen the picture also uses the place beside the camera. Not
        // imePadding() and safeDrawingPadding(): one in the place of the other
        // keeps the insets of the first.
        val edges = if (fullscreen && streaming) WindowInsets.ime else WindowInsets.safeDrawing
        Box(modifier = Modifier.fillMaxSize().windowInsetsPadding(edges)) {
            if (current is PcRemoteState.Streaming) {
                val visible = frame
                Column(modifier = Modifier.fillMaxSize()) {
                    if (bars) {
                        PcTopBar(
                            onFullscreen = { fullscreen = true },
                            onClose = {
                                viewModel.stop()
                                onClose()
                            },
                        )
                    }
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
                                viewport = viewport,
                                panMode = panMode,
                                viewModel = viewModel,
                                onTouch = { touching ->
                                    moves.touching = touching
                                    if (touching) {
                                        if (moves.zoom != null) {
                                            follow.zoomDropped()
                                        }
                                        stopMoving()
                                    }
                                },
                                onTap = { x, y ->
                                    val now = SystemClock.uptimeMillis()
                                    moves.tappedAt = now
                                    follow.tapped(x, y, now)
                                },
                                onView = ::showByHand,
                            )
                        } else {
                            Text(
                                text = stringResource(R.string.pc_connecting),
                                color = Color.White,
                                style = MaterialTheme.typography.bodyMedium,
                                modifier = Modifier.align(Alignment.Center),
                            )
                        }
                        if (fullscreen) {
                            PcBubble(
                                menu = bubbleMenu,
                                onMenu = { bubbleMenu = it },
                                keyboardOpen = keyboardOpen,
                                onKeyboard = ::toggleKeyboard,
                                onCombo = { combo ->
                                    bubbleMenu = PcBubbleMenu.Closed
                                    sendShortcut(combo)
                                },
                                zoomed = viewport.zoomed,
                                panMode = panMode,
                                onPanMode = { panMode = !panMode },
                                onExit = {
                                    bubbleMenu = PcBubbleMenu.Closed
                                    fullscreen = false
                                },
                            )
                        }
                    }
                    if (bars && showHint) {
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
                    if (bars) {
                        val zoomBy = { factor: Float ->
                            val fit = viewport.fit
                            showByHand(
                                PcViewMath.zoom(
                                    viewport.view,
                                    fit,
                                    factor,
                                    fit.viewWidth / 2f,
                                    fit.viewHeight / 2f,
                                ),
                            )
                        }
                        PcControls(
                            keyboardOpen = keyboardOpen,
                            onKeyboard = ::toggleKeyboard,
                            onCombo = ::sendShortcut,
                            panMode = panMode,
                            onPanMode = { panMode = !panMode },
                            viewport = viewport,
                            onZoomIn = { zoomBy(1.35f) },
                            onZoomOut = { zoomBy(1f / 1.35f) },
                            onZoomReset = { showByHand(PcViewMath.View()) },
                            quality = quality,
                            onQuality = viewModel::setQuality,
                            autoZoom = autoZoom,
                            onAutoZoom = viewModel::setAutoZoom,
                            onMenu = { toolbarMenu = it },
                        )
                    }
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
                        view.onText = { text ->
                            viewModel.text(text)
                            moveFor(follow.typed(SystemClock.uptimeMillis()))
                        }
                        view.onKey = { key, down ->
                            viewModel.key(key, down, 0)
                            if (down) {
                                moveFor(follow.typed(SystemClock.uptimeMillis()))
                            }
                        }
                        view.onShortcut = ::sendShortcut
                        keyboardView = view
                    }
                },
                modifier = Modifier.size(1.dp).align(Alignment.BottomStart),
            )
        }
    }
}

/** What moves the view, outside the composition: nothing here is drawn. */
private class PcMoves {
    /** The running or waiting move of the view. */
    var job: Job? = null

    /** The zoom to a line of text that waits or runs in [job]. */
    var zoom: PcFollow.Move.Focus? = null

    /** A finger is on the picture. */
    var touching = false

    /** Time of the last tap on the picture. */
    var tappedAt = 0L

    /** [before] holds the view from before the zoom to the text. */
    var saved = false

    /** Null when the whole picture was visible. */
    var before: PcViewMath.Camera? = null

    var keyboardSeen = false

    /** A menu of the toolbar opened while the keyboard was open. */
    var menuOverKeyboard = false
}

/** Hide the system bars and turn the phone on its side while [on] is true. */
@Composable
private fun FullScreen(on: Boolean) {
    val activity = LocalActivity.current ?: return
    val focused = LocalWindowInfo.current.isWindowFocused
    DisposableEffect(on, focused) {
        val window = activity.window
        val bars = WindowCompat.getInsetsController(window, window.decorView)
        if (on) {
            bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            bars.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            bars.show(WindowInsetsCompat.Type.systemBars())
        }
        onDispose { }
    }
    DisposableEffect(on) {
        if (on) {
            val window = activity.window
            val cutout = window.attributes.layoutInDisplayCutoutMode
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            }
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
            onDispose {
                activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_FULL_SENSOR
                window.attributes = window.attributes.apply { layoutInDisplayCutoutMode = cutout }
            }
        } else {
            onDispose { }
        }
    }
}

@Composable
private fun PcTopBar(onFullscreen: () -> Unit, onClose: () -> Unit) {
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
        TextButton(onClick = onFullscreen, modifier = Modifier.height(44.dp)) {
            Icon(
                painter = painterResource(R.drawable.ic_pc_fullscreen),
                contentDescription = null,
                modifier = Modifier.size(18.dp),
            )
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.pc_fullscreen), maxLines = 1)
        }
        TextButton(onClick = onClose, modifier = Modifier.height(44.dp)) {
            Text(stringResource(R.string.close))
        }
    }
}

@Composable
private fun PcCanvas(
    frame: PcRemoteFrame,
    viewport: PcViewport,
    panMode: Boolean,
    viewModel: PcRemoteViewModel,
    onTouch: (Boolean) -> Unit,
    onTap: (Float, Float) -> Int,
    onView: (PcViewMath.View) -> Unit,
) {
    val scrollStep = with(LocalDensity.current) { 48.dp.toPx() }
    val doubleTapReach = with(LocalDensity.current) { 24.dp.toPx() }
    val slop = LocalViewConfiguration.current.touchSlop
    val latestPan by rememberUpdatedState(panMode)
    val latestTouch by rememberUpdatedState(onTouch)
    val latestTap by rememberUpdatedState(onTap)
    val latestView by rememberUpdatedState(onView)
    val clicks = remember { PcClicks(doubleTapReach) }
    Canvas(
        modifier = Modifier
            .fillMaxSize()
            .onSizeChanged { viewport.resize(it.width.toFloat(), it.height.toFloat()) }
            .pointerInput(Unit) {
                awaitEachGesture {
                    trackPcGesture(
                        viewModel = viewModel,
                        viewport = viewport,
                        clicks = clicks,
                        panMode = { latestPan },
                        onTouch = { latestTouch(it) },
                        onTap = { x, y -> latestTap(x, y) },
                        onView = { latestView(it) },
                        scrollStepPx = scrollStep,
                        slop = slop,
                    )
                }
            },
    ) {
        val bitmap = frame.bitmap
        val dest = PcViewMath.destination(viewport.fit, viewport.view)
        if (dest.width > 0f && dest.height > 0f) {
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
}

@Composable
private fun PcControls(
    keyboardOpen: Boolean,
    onKeyboard: () -> Unit,
    onCombo: (String) -> Unit,
    panMode: Boolean,
    onPanMode: () -> Unit,
    viewport: PcViewport,
    onZoomIn: () -> Unit,
    onZoomOut: () -> Unit,
    onZoomReset: () -> Unit,
    quality: PcQuality,
    onQuality: (PcQuality) -> Unit,
    autoZoom: Boolean,
    onAutoZoom: (Boolean) -> Unit,
    onMenu: (Boolean) -> Unit,
) {
    var combosOpen by remember { mutableStateOf(false) }
    var pictureOpen by remember { mutableStateOf(false) }
    LaunchedEffect(combosOpen || pictureOpen) { onMenu(combosOpen || pictureOpen) }
    DisposableEffect(Unit) { onDispose { onMenu(false) } }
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
                DropdownMenu(
                    expanded = combosOpen,
                    onDismissRequest = { combosOpen = false },
                    properties = MENU_KEEPS_KEYBOARD,
                ) {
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
            if (viewport.zoomed) {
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
                text = "${(viewport.view.scale * 100f).roundToInt()}%",
                description = stringResource(R.string.pc_zoom_reset),
                onClick = onZoomReset,
            )
            ToolButton(
                text = "+",
                description = stringResource(R.string.pc_zoom_in),
                onClick = onZoomIn,
            )
            Box {
                ToolButton(
                    text = stringResource(R.string.pc_picture) + " \u25BE",
                    active = pictureOpen,
                    onClick = { pictureOpen = true },
                )
                DropdownMenu(
                    expanded = pictureOpen,
                    onDismissRequest = { pictureOpen = false },
                    properties = MENU_KEEPS_KEYBOARD,
                ) {
                    ChoiceItem(
                        title = stringResource(R.string.pc_quality_sharp),
                        body = stringResource(R.string.pc_quality_sharp_body),
                        control = { RadioButton(selected = quality == PcQuality.Sharp, onClick = null) },
                        onClick = {
                            pictureOpen = false
                            onQuality(PcQuality.Sharp)
                        },
                    )
                    ChoiceItem(
                        title = stringResource(R.string.pc_quality_light),
                        body = stringResource(R.string.pc_quality_light_body),
                        control = { RadioButton(selected = quality == PcQuality.Light, onClick = null) },
                        onClick = {
                            pictureOpen = false
                            onQuality(PcQuality.Light)
                        },
                    )
                    HorizontalDivider()
                    ChoiceItem(
                        title = stringResource(R.string.pc_auto_zoom),
                        body = stringResource(R.string.pc_auto_zoom_body),
                        control = { Checkbox(checked = autoZoom, onCheckedChange = null) },
                        onClick = {
                            pictureOpen = false
                            onAutoZoom(!autoZoom)
                        },
                    )
                }
            }
        }
    }
}

/**
 * A menu that takes touches and Back, but leaves the keyboard open. A usual menu
 * closes the keyboard, and with it the zoom to the text.
 */
private val MENU_KEEPS_KEYBOARD = PopupProperties(
    flags = WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH or
        WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM,
)

/** A menu entry with a title, a line that explains it and a radio or check box. */
@Composable
private fun ChoiceItem(
    title: String,
    body: String,
    control: @Composable () -> Unit,
    onClick: () -> Unit,
) {
    DropdownMenuItem(
        leadingIcon = control,
        text = {
            Column(modifier = Modifier.padding(vertical = 6.dp)) {
                Text(title, style = MaterialTheme.typography.bodyLarge)
                Text(
                    text = body,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        onClick = onClick,
    )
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

/**
 * Puts the second click of a double click at the place of the first one. A
 * finger never hits the same pixel twice, and Windows allows only a few.
 */
internal class PcClicks(private val reachPx: Float) {
    private var at = 0L
    private var touch = Offset.Unspecified
    private var spot = 0f to 0f

    fun place(point: Offset, aimed: Pair<Float, Float>, now: Long): Pair<Float, Float> {
        val again = touch != Offset.Unspecified && now - at < DOUBLE_CLICK_MS &&
            (point - touch).getDistance() < reachPx
        if (!again) {
            spot = aimed
        }
        touch = point
        at = now
        return spot
    }

    private companion object {
        const val DOUBLE_CLICK_MS = 400L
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
    viewport: PcViewport,
    clicks: PcClicks,
    panMode: () -> Boolean,
    onTouch: (Boolean) -> Unit,
    onTap: (Float, Float) -> Int,
    onView: (PcViewMath.View) -> Unit,
    scrollStepPx: Float,
    slop: Float,
) {
    val first = awaitFirstDown(requireUnconsumed = false)
    onTouch(true)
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
        PcViewMath.toPicture(point.x, point.y, viewport.fit, viewport.view)

    // The place that the user aimed at. The view may change its size before
    // the finger lifts, for example when the keyboard closes.
    val aimed = pictureAt(startSingle)

    fun click() {
        val spot = clicks.place(startSingle, aimed ?: return, SystemClock.uptimeMillis())
        viewModel.pointerButton(spot.first, spot.second, 1, true)
        viewModel.pointerButton(spot.first, spot.second, 1, false, onTap(spot.first, spot.second))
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
                    GestureMode.Undecided -> click()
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
                                viewport.view,
                                viewport.fit,
                                apart / lastDistance,
                                centroid.x,
                                centroid.y,
                            )
                            val delta = centroid - lastCentroid
                            next = PcViewMath.pan(next, viewport.fit, delta.x, delta.y)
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
                        if (panMode() && viewport.zoomed) {
                            mode = GestureMode.Pan
                        } else {
                            val start = aimed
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
                    onView(PcViewMath.pan(viewport.view, viewport.fit, delta.x, delta.y))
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
        onTouch(false)
    }
}

private fun midpoint(a: Offset, b: Offset): Offset = Offset((a.x + b.x) / 2f, (a.y + b.y) / 2f)

private fun distance(a: Offset, b: Offset): Float = (a - b).getDistance()
