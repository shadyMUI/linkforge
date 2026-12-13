package com.linkforge.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.linkforge.app.R

/** Lists the runtime permissions the app still needs. */
@Composable
fun PermissionChecklist(
    cameraGranted: Boolean,
    notificationsGranted: Boolean,
    notificationAccessGranted: Boolean,
    smsGranted: Boolean,
    photosGranted: Boolean,
    filesGranted: Boolean,
    onRequest: () -> Unit,
    onOpenNotificationAccess: () -> Unit,
    onOpenFilesAccess: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val missing =
        !cameraGranted || !notificationsGranted || !notificationAccessGranted ||
            !smsGranted || !photosGranted || !filesGranted
    if (!missing) {
        return
    }
    Card(
        modifier = modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surfaceVariant,
        ),
    ) {
        Column(modifier = Modifier.padding(20.dp)) {
            Text(
                text = "Permissions",
                style = MaterialTheme.typography.titleLarge,
                color = MaterialTheme.colorScheme.onSurface,
            )
            Spacer(modifier = Modifier.size(12.dp))
            PermissionRow(
                title = stringResource(R.string.camera_title),
                body = stringResource(R.string.camera_body),
                granted = cameraGranted,
            )
            Spacer(modifier = Modifier.size(12.dp))
            PermissionRow(
                title = stringResource(R.string.notifications_title),
                body = stringResource(R.string.notifications_body),
                granted = notificationsGranted,
            )
            Spacer(modifier = Modifier.size(12.dp))
            PermissionRow(
                title = stringResource(R.string.notification_access_title),
                body = stringResource(R.string.notification_access_body),
                granted = notificationAccessGranted,
            )
            Spacer(modifier = Modifier.size(12.dp))
            PermissionRow(
                title = stringResource(R.string.sms_title),
                body = stringResource(R.string.sms_body),
                granted = smsGranted,
            )
            Spacer(modifier = Modifier.size(12.dp))
            PermissionRow(
                title = stringResource(R.string.photos_title),
                body = stringResource(R.string.photos_body),
                granted = photosGranted,
            )
            Spacer(modifier = Modifier.size(12.dp))
            PermissionRow(
                title = stringResource(R.string.files_title),
                body = stringResource(R.string.files_body),
                granted = filesGranted,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
            ) {
                TextButton(onClick = onRequest) {
                    Text(stringResource(R.string.grant_button))
                }
                TextButton(onClick = onOpenFilesAccess) {
                    Text(stringResource(R.string.files_button))
                }
                TextButton(onClick = onOpenNotificationAccess) {
                    Text(stringResource(R.string.notification_access_button))
                }
            }
        }
    }
}

@Composable
private fun PermissionRow(title: String, body: String, granted: Boolean) {
    Row(
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.Start,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Box(
            modifier = Modifier
                .padding(top = 5.dp)
                .size(8.dp)
                .clip(CircleShape)
                .background(
                    if (granted) {
                        MaterialTheme.colorScheme.primary
                    } else {
                        MaterialTheme.colorScheme.secondary
                    },
                ),
        )
        Spacer(modifier = Modifier.width(12.dp))
        Column {
            Text(
                text = title,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
            )
            Text(
                text = body,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
