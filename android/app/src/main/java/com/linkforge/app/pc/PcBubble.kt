package com.linkforge.app.pc

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.linkforge.app.R

/** What the bubble shows next to it. */
enum class PcBubbleMenu { Closed, Actions, Combos }

private val BUBBLE = 48.dp

/** Visible on a white page and on the black bars beside the picture. */
private val BUBBLE_COLOR = Color(0xFF3A4150)

/**
 * The controls of the full screen: a bubble at the left edge that opens the
 * shortcuts and the keyboard. It moves up and down, out of the way of the text.
 */
@Composable
fun PcBubble(
    menu: PcBubbleMenu,
    onMenu: (PcBubbleMenu) -> Unit,
    keyboardOpen: Boolean,
    onKeyboard: () -> Unit,
    onCombo: (String) -> Unit,
    zoomed: Boolean,
    panMode: Boolean,
    onPanMode: () -> Unit,
    onExit: () -> Unit,
) {
    var place by rememberSaveable { mutableFloatStateOf(0.4f) }
    if (menu != PcBubbleMenu.Closed) {
        // A touch outside only closes the menu and does not click on the PC.
        Box(
            modifier = Modifier
                .fillMaxSize()
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = { onMenu(PcBubbleMenu.Closed) },
                ),
        )
    }
    BoxWithConstraints(
        modifier = Modifier
            .fillMaxSize()
            .windowInsetsPadding(WindowInsets.displayCutout)
            .padding(horizontal = 12.dp, vertical = 8.dp),
    ) {
        val room = (maxHeight - BUBBLE).coerceAtLeast(0.dp)
        val roomPx by rememberUpdatedState(with(LocalDensity.current) { room.toPx() })
        val bubbleLabel = stringResource(R.string.pc_bubble)
        Row(
            modifier = Modifier.offset(y = room * place),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                contentAlignment = Alignment.Center,
                modifier = Modifier
                    .size(BUBBLE)
                    .systemGestureExclusion()
                    .clip(CircleShape)
                    .background(BUBBLE_COLOR.copy(alpha = if (menu == PcBubbleMenu.Closed) 0.6f else 0.9f))
                    .border(1.dp, Color.White.copy(alpha = 0.35f), CircleShape)
                    .clickable(onClickLabel = bubbleLabel) {
                        onMenu(if (menu == PcBubbleMenu.Closed) PcBubbleMenu.Actions else PcBubbleMenu.Closed)
                    }
                    .pointerInput(Unit) {
                        detectVerticalDragGestures { change, dy ->
                            change.consume()
                            if (roomPx > 0f) {
                                place = (place + dy / roomPx).coerceIn(0f, 1f)
                            }
                        }
                    },
            ) {
                Icon(
                    painter = painterResource(R.drawable.ic_pc_bubble),
                    contentDescription = bubbleLabel,
                    tint = Color.White.copy(alpha = 0.9f),
                    modifier = Modifier.size(22.dp),
                )
            }
            if (menu == PcBubbleMenu.Actions) {
                Row(
                    modifier = Modifier.horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    BubbleButton(
                        icon = R.drawable.ic_pc_bubble,
                        text = stringResource(R.string.pc_combos),
                        onClick = { onMenu(PcBubbleMenu.Combos) },
                    )
                    BubbleButton(
                        icon = R.drawable.ic_pc_keyboard,
                        text = stringResource(R.string.pc_keyboard),
                        active = keyboardOpen,
                        onClick = {
                            onMenu(PcBubbleMenu.Closed)
                            onKeyboard()
                        },
                    )
                    if (zoomed) {
                        BubbleIcon(
                            icon = R.drawable.ic_pc_move,
                            description = stringResource(R.string.pc_pan),
                            active = panMode,
                            onClick = {
                                onMenu(PcBubbleMenu.Closed)
                                onPanMode()
                            },
                        )
                    }
                    BubbleIcon(
                        icon = R.drawable.ic_pc_fullscreen_exit,
                        description = stringResource(R.string.pc_fullscreen_exit),
                        onClick = onExit,
                    )
                }
            }
        }
        if (menu == PcBubbleMenu.Combos) {
            CombosPanel(
                onCombo = onCombo,
                modifier = Modifier
                    .align(Alignment.Center)
                    .padding(start = BUBBLE + 10.dp),
            )
        }
    }
}

@Composable
private fun CombosPanel(onCombo: (String) -> Unit, modifier: Modifier = Modifier) {
    Surface(
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.surface.copy(alpha = 0.96f),
        contentColor = MaterialTheme.colorScheme.onSurface,
        modifier = modifier.widthIn(max = 640.dp),
    ) {
        LazyVerticalGrid(
            columns = GridCells.Adaptive(minSize = 170.dp),
            contentPadding = PaddingValues(10.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            items(PcCombos.all, key = { it.combo }) { combo ->
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(MaterialTheme.colorScheme.surfaceVariant)
                        .clickable { onCombo(combo.combo) }
                        .padding(horizontal = 14.dp, vertical = 8.dp),
                ) {
                    Text(combo.keys, style = MaterialTheme.typography.labelLarge, maxLines = 1)
                    Text(
                        text = stringResource(combo.label),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}

@Composable
private fun BubbleButton(
    @DrawableRes icon: Int,
    text: String,
    active: Boolean = false,
    onClick: () -> Unit,
) {
    Surface(
        onClick = onClick,
        shape = CircleShape,
        color = if (active) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surface,
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 18.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(painterResource(icon), contentDescription = null, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(10.dp))
            Text(text, style = MaterialTheme.typography.labelLarge, maxLines = 1)
        }
    }
}

@Composable
private fun BubbleIcon(
    @DrawableRes icon: Int,
    description: String,
    active: Boolean = false,
    onClick: () -> Unit,
) {
    Surface(
        onClick = onClick,
        shape = CircleShape,
        color = if (active) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surface,
        modifier = Modifier.size(BUBBLE),
    ) {
        Box(contentAlignment = Alignment.Center) {
            Icon(painterResource(icon), contentDescription = description, modifier = Modifier.size(20.dp))
        }
    }
}
