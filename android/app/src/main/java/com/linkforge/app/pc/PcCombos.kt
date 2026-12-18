package com.linkforge.app.pc

import androidx.annotation.StringRes
import com.linkforge.app.R

/** One entry of the shortcuts menu shown above the PC picture. */
data class PcCombo(
    @StringRes val label: Int,
    val keys: String,
    val combo: String,
)

/** Shortcuts with Ctrl, Shift, Alt and the Windows key, as sent to the PC. */
object PcCombos {
    val all: List<PcCombo> = listOf(
        PcCombo(R.string.combo_copy, "Ctrl+C", "ctrl+c"),
        PcCombo(R.string.combo_paste, "Ctrl+V", "ctrl+v"),
        PcCombo(R.string.combo_cut, "Ctrl+X", "ctrl+x"),
        PcCombo(R.string.combo_undo, "Ctrl+Z", "ctrl+z"),
        PcCombo(R.string.combo_redo, "Ctrl+Y", "ctrl+y"),
        PcCombo(R.string.combo_select_all, "Ctrl+A", "ctrl+a"),
        PcCombo(R.string.combo_save, "Ctrl+S", "ctrl+s"),
        PcCombo(R.string.combo_find, "Ctrl+F", "ctrl+f"),
        PcCombo(R.string.combo_print, "Ctrl+P", "ctrl+p"),
        PcCombo(R.string.combo_new_tab, "Ctrl+T", "ctrl+t"),
        PcCombo(R.string.combo_close_tab, "Ctrl+W", "ctrl+w"),
        PcCombo(R.string.combo_next_tab, "Ctrl+Tab", "ctrl+tab"),
        PcCombo(R.string.combo_prev_tab, "Ctrl+Shift+Tab", "ctrl+shift+tab"),
        PcCombo(R.string.combo_next_window, "Alt+Tab", "alt+tab"),
        PcCombo(R.string.combo_close_window, "Alt+F4", "alt+f4"),
        PcCombo(R.string.combo_back, "Alt+\u2190", "alt+left"),
        PcCombo(R.string.combo_forward, "Alt+\u2192", "alt+right"),
        PcCombo(R.string.combo_start, "Win", "win"),
        PcCombo(R.string.combo_desktop, "Win+D", "win+d"),
        PcCombo(R.string.combo_explorer, "Win+E", "win+e"),
        PcCombo(R.string.combo_lock, "Win+L", "win+l"),
        PcCombo(R.string.combo_task_manager, "Ctrl+Shift+Esc", "ctrl+shift+esc"),
        PcCombo(R.string.combo_context_menu, "Shift+F10", "shift+f10"),
        PcCombo(R.string.combo_refresh, "F5", "f5"),
        PcCombo(R.string.combo_screenshot, "Stampa", "printscreen"),
        PcCombo(R.string.combo_escape, "Esc", "escape"),
    )
}
