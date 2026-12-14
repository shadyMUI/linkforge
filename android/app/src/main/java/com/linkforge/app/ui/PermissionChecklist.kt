package com.linkforge.app.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import com.linkforge.app.R

/** One thing the user can allow, with the action that asks for it. */
data class PermissionItem(
    val title: String,
    val body: String,
    val granted: Boolean,
    val onAllow: () -> Unit,
)

/**
 * Lists what LinkForge still needs, one row and one button per feature.
 * Granted rows disappear, so the list shrinks while the user works on it.
 */
@Composable
fun PermissionChecklist(items: List<PermissionItem>, modifier: Modifier = Modifier) {
    val missing = items.filterNot { it.granted }
    if (missing.isEmpty()) {
        return
    }
    Card(
        modifier = modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surface,
        ),
    ) {
        Column(modifier = Modifier.padding(20.dp)) {
            Text(
                text = stringResource(R.string.permissions_title),
                style = MaterialTheme.typography.titleLarge,
                color = MaterialTheme.colorScheme.onSurface,
            )
            Text(
                text = stringResource(R.string.permissions_body),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 4.dp),
            )
            missing.forEach { item ->
                Spacer(modifier = Modifier.size(16.dp))
                PermissionRow(item)
            }
        }
    }
}

@Composable
private fun PermissionRow(item: PermissionItem) {
    val state = stringResource(R.string.permission_off)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth().semantics { stateDescription = state },
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = item.title,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
            )
            Text(
                text = item.body,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Spacer(modifier = Modifier.width(12.dp))
        TextButton(onClick = item.onAllow) {
            Text(stringResource(R.string.allow_button))
        }
    }
}
