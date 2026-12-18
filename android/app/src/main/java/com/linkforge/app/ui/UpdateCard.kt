package com.linkforge.app.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.linkforge.app.BuildConfig
import com.linkforge.app.R
import com.linkforge.app.update.UpdateState

/**
 * GitHub update card and the small "Check for updates" row under it.
 *
 * Android always asks the user to confirm the install, so the last step is a
 * button that opens the system installer. Until LinkForge is on the Play
 * Store, this is the update path on the phone.
 */
@Composable
fun UpdateSection(
    state: UpdateState,
    onCheck: () -> Unit,
    onDownload: () -> Unit,
    onInstall: () -> Unit,
    onAllow: () -> Unit,
) {
    when (state) {
        is UpdateState.Checking -> UpdateCard {
            Text(
                text = stringResource(R.string.updates_checking),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
            )
        }
        is UpdateState.Available -> UpdateCard {
            Text(
                text = stringResource(R.string.updates_available, state.version),
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (state.notes.isNotBlank()) {
                Spacer(modifier = Modifier.height(6.dp))
                Text(
                    text = state.notes,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 4,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Spacer(modifier = Modifier.height(12.dp))
            Button(
                onClick = onDownload,
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text(stringResource(R.string.updates_download))
            }
        }
        is UpdateState.Downloading -> {
            val percent = if (state.total > 0) {
                ((state.done * 100) / state.total).toInt().coerceIn(0, 100)
            } else {
                0
            }
            UpdateCard {
                Text(
                    text = stringResource(R.string.updates_downloading, percent),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                )
                Spacer(modifier = Modifier.height(12.dp))
                LinearProgressIndicator(
                    progress = { percent / 100f },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }
        is UpdateState.Ready -> UpdateCard {
            Text(
                text = stringResource(R.string.updates_ready),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
            )
            Spacer(modifier = Modifier.height(12.dp))
            Button(
                onClick = onInstall,
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text(stringResource(R.string.updates_install))
            }
        }
        is UpdateState.NeedsPermission -> UpdateCard {
            Text(
                text = stringResource(R.string.updates_permission),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
            )
            Spacer(modifier = Modifier.height(12.dp))
            Button(
                onClick = onAllow,
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text(stringResource(R.string.updates_open_settings))
            }
        }
        is UpdateState.Failed -> UpdateCard {
            Text(
                text = stringResource(R.string.updates_failed),
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.error,
            )
            Spacer(modifier = Modifier.height(4.dp))
            Text(
                text = state.message,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        else -> Unit
    }
    if (state !is UpdateState.Idle && state !is UpdateState.UpToDate) {
        Spacer(modifier = Modifier.height(12.dp))
    }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Text(
            text = stringResource(R.string.updates_version, BuildConfig.VERSION_NAME),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
        )
        OutlinedButton(
            onClick = onCheck,
            enabled = state !is UpdateState.Checking && state !is UpdateState.Downloading,
        ) {
            Text(stringResource(R.string.updates_check))
        }
    }
}

@Composable
private fun UpdateCard(content: @Composable ColumnScope.() -> Unit) {
    Card(
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.primary.copy(alpha = 0.12f),
        ),
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(20.dp),
            content = content,
        )
    }
}
