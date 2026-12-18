package com.linkforge.app.ui

import android.Manifest
import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.linkforge.app.R
import com.linkforge.app.data.Pin
import com.linkforge.app.files.FileStore
import com.linkforge.app.pc.PcRemoteActivity
import com.linkforge.app.phone.CallStore
import com.linkforge.app.phone.ContactStore
import com.linkforge.app.photo.PhotoStore
import com.linkforge.app.pro.ProState
import com.linkforge.app.session.ConnectionState
import com.linkforge.app.sms.SmsStore
import com.linkforge.app.update.UpdateState
import kotlinx.coroutines.awaitCancellation
import uniffi.linkforge_core.DiscoveredPeerInfo

/** Entry screen: permissions, QR pairing, pinned desktops and live status. */
class OnboardingActivity : ComponentActivity() {

    private var multicastLock: WifiManager.MulticastLock? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            LinkForgeTheme {
                val viewModel: OnboardingViewModel = viewModel()
                OnboardingFlow(viewModel)
            }
        }
    }

    override fun onStart() {
        super.onStart()
        val wifi = getSystemService(WifiManager::class.java)
        if (wifi != null) {
            val lock = wifi.createMulticastLock(MULTICAST_TAG)
            lock.setReferenceCounted(false)
            lock.acquire()
            multicastLock = lock
        }
    }

    override fun onStop() {
        multicastLock?.let { if (it.isHeld) it.release() }
        multicastLock = null
        super.onStop()
    }

    private companion object {
        const val MULTICAST_TAG = "linkforge-mdns"
    }
}

@Composable
private fun OnboardingFlow(viewModel: OnboardingViewModel) {
    val state by viewModel.connection.collectAsStateWithLifecycle()
    val pins by viewModel.pins.collectAsStateWithLifecycle()
    val peers by viewModel.peers.collectAsStateWithLifecycle()
    val mirroring by viewModel.mirroring.collectAsStateWithLifecycle()
    val remoteEnabled by viewModel.remoteEnabled.collectAsStateWithLifecycle()
    val proState by viewModel.proState.collectAsStateWithLifecycle()
    val updateState by viewModel.update.collectAsStateWithLifecycle()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val context = LocalContext.current

    var scanning by rememberSaveable { mutableStateOf(false) }
    var showProGuide by rememberSaveable { mutableStateOf(false) }
    var cameraGranted by remember { mutableStateOf(context.hasCameraPermission()) }
    var notificationsGranted by remember { mutableStateOf(context.hasNotificationPermission()) }
    var notificationAccess by remember { mutableStateOf(context.hasNotificationAccess()) }
    var smsGranted by remember { mutableStateOf(SmsStore.hasPermission(context)) }
    var photosGranted by remember { mutableStateOf(PhotoStore.hasPermission(context)) }
    var filesGranted by remember { mutableStateOf(FileStore.hasAccess(context)) }
    var batteryFree by remember { mutableStateOf(context.isBatteryUnrestricted()) }
    var contactsGranted by remember { mutableStateOf(ContactStore.hasPermission(context)) }
    var callsGranted by remember { mutableStateOf(CallStore.hasPermission(context)) }

    // The access is a system setting, so it can change while the app is away.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        notificationAccess = context.hasNotificationAccess()
        smsGranted = SmsStore.hasPermission(context)
        photosGranted = PhotoStore.hasPermission(context)
        filesGranted = FileStore.hasAccess(context)
        batteryFree = context.isBatteryUnrestricted()
        contactsGranted = ContactStore.hasPermission(context)
        callsGranted = CallStore.hasPermission(context)
        if (smsGranted) {
            SmsStore.refresh()
        }
        viewModel.refreshPro()
        viewModel.refreshUpdatePermission()
        viewModel.connectLast()
    }

    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        cameraGranted = context.hasCameraPermission()
        notificationsGranted = context.hasNotificationPermission()
        smsGranted = SmsStore.hasPermission(context)
        photosGranted = PhotoStore.hasPermission(context)
        contactsGranted = ContactStore.hasPermission(context)
        callsGranted = CallStore.hasPermission(context)
        if (smsGranted) {
            SmsStore.refresh()
        }
    }

    fun ask(vararg names: String) = permissionLauncher.launch(arrayOf(*names))

    val permissions = listOf(
        PermissionItem(
            stringResource(R.string.battery_title),
            stringResource(R.string.battery_body),
            batteryFree,
            context::askBatteryUnrestricted,
        ),
        PermissionItem(
            stringResource(R.string.notification_access_title),
            stringResource(R.string.notification_access_body),
            notificationAccess,
        ) { context.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) },
        PermissionItem(
            stringResource(R.string.remote_off_title),
            stringResource(R.string.remote_off_body),
            remoteEnabled,
        ) { context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)) },
        PermissionItem(
            stringResource(R.string.sms_title),
            stringResource(R.string.sms_body),
            smsGranted,
        ) { ask(Manifest.permission.READ_SMS, Manifest.permission.SEND_SMS) },
        PermissionItem(
            stringResource(R.string.contacts_title),
            stringResource(R.string.contacts_body),
            contactsGranted,
        ) { ask(Manifest.permission.READ_CONTACTS) },
        PermissionItem(
            stringResource(R.string.calls_title),
            stringResource(R.string.calls_body),
            callsGranted,
        ) { ask(*CallStore.PERMISSIONS.toTypedArray()) },
        PermissionItem(
            stringResource(R.string.photos_title),
            stringResource(R.string.photos_body),
            photosGranted,
        ) { ask(photoPermission()) },
        PermissionItem(
            stringResource(R.string.files_title),
            stringResource(R.string.files_body),
            filesGranted,
            context::openAllFilesSettings,
        ),
        PermissionItem(
            stringResource(R.string.notifications_title),
            stringResource(R.string.notifications_body),
            notificationsGranted,
        ) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                ask(Manifest.permission.POST_NOTIFICATIONS)
            }
        },
    )

    val homeVisible = !scanning && state !is ConnectionState.Connected

    LaunchedEffect(lifecycle, homeVisible) {
        if (!homeVisible) {
            viewModel.stopDiscovery()
            return@LaunchedEffect
        }
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            viewModel.startDiscovery()
            try {
                awaitCancellation()
            } finally {
                viewModel.stopDiscovery()
            }
        }
    }

    LaunchedEffect(state) {
        if (state is ConnectionState.Connected) {
            viewModel.refreshPins()
        }
    }

    Surface(
        modifier = Modifier.fillMaxSize(),
        color = MaterialTheme.colorScheme.background,
    ) {
        if (showProGuide) {
            ProGuideScreen(onClose = { showProGuide = false })
        } else {
            Box(modifier = Modifier.fillMaxSize()) {
                when (val current = state) {
                    is ConnectionState.Connected -> StatusScreen(
                        state = current,
                        onDisconnect = viewModel::disconnect,
                        onSendClipboard = viewModel::sendClipboard,
                        onOpenPc = {
                            context.startActivity(Intent(context, PcRemoteActivity::class.java))
                        },
                        mirroring = mirroring,
                        onStopMirror = viewModel::stopMirror,
                        permissions = permissions,
                        onOpenPro = { showProGuide = true },
                        proState = proState,
                        onActivatePro = viewModel::activatePro,
                        onOpenShizuku = viewModel::openShizuku,
                        update = updateState,
                        onCheckUpdate = viewModel::checkUpdate,
                        onDownloadUpdate = viewModel::downloadUpdate,
                        onInstallUpdate = viewModel::installUpdate,
                        onAllowUpdate = viewModel::openUpdateSettings,
                    )
                    else -> {
                        if (scanning) {
                            QrScannerScreen(
                                onDecoded = { uri ->
                                    scanning = false
                                    viewModel.connect(uri)
                                },
                                onClose = { scanning = false },
                            )
                        } else {
                            HomeScreen(
                                state = current,
                                pins = pins,
                                peers = peers,
                                permissions = permissions,
                                onScan = {
                                    if (cameraGranted) {
                                        scanning = true
                                    } else {
                                        ask(Manifest.permission.CAMERA)
                                    }
                                },
                                onConnectPin = viewModel::connect,
                                onRetry = viewModel::retryNow,
                                onOpenPro = { showProGuide = true },
                                proState = proState,
                                onActivatePro = viewModel::activatePro,
                                onOpenShizuku = viewModel::openShizuku,
                                update = updateState,
                                onCheckUpdate = viewModel::checkUpdate,
                                onDownloadUpdate = viewModel::downloadUpdate,
                                onInstallUpdate = viewModel::installUpdate,
                                onAllowUpdate = viewModel::openUpdateSettings,
                            )
                        }
                    }
                }
                if (state is ConnectionState.Connecting) {
                    ConnectingBar((state as ConnectionState.Connecting).label)
                }
            }
        }
    }
}

@Composable
private fun HomeScreen(
    state: ConnectionState,
    pins: List<Pin>,
    peers: List<DiscoveredPeerInfo>,
    permissions: List<PermissionItem>,
    onScan: () -> Unit,
    onConnectPin: (Pin) -> Unit,
    onRetry: () -> Unit,
    onOpenPro: () -> Unit,
    proState: ProState,
    onActivatePro: () -> Unit,
    onOpenShizuku: () -> Unit,
    update: UpdateState,
    onCheckUpdate: () -> Unit,
    onDownloadUpdate: () -> Unit,
    onInstallUpdate: () -> Unit,
    onAllowUpdate: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .safeDrawingPadding()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 24.dp, vertical = 20.dp),
    ) {
        BrandHeader()
        Spacer(modifier = Modifier.height(20.dp))
        UpdateSection(
            state = update,
            onCheck = onCheckUpdate,
            onDownload = onDownloadUpdate,
            onInstall = onInstallUpdate,
            onAllow = onAllowUpdate,
        )
        Spacer(modifier = Modifier.height(24.dp))

        if (state is ConnectionState.Failed) {
            FailureCard(state.message)
            Spacer(modifier = Modifier.height(16.dp))
        }
        if (state is ConnectionState.Waiting) {
            WaitingCard(state.label, onRetry)
            Spacer(modifier = Modifier.height(28.dp))
        }

        if (pins.isNotEmpty()) {
            SectionTitle(stringResource(R.string.known_title))
            Column(
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier.padding(top = 12.dp, bottom = 16.dp),
            ) {
                pins.forEach { pin ->
                    PinRow(pin = pin, onConnect = { onConnectPin(pin) })
                }
            }
        }

        Card(
            colors = CardDefaults.cardColors(
                containerColor = MaterialTheme.colorScheme.surface,
            ),
        ) {
            Column(modifier = Modifier.padding(20.dp)) {
                Text(
                    text = stringResource(
                        if (pins.isEmpty()) R.string.pair_title else R.string.pair_another,
                    ),
                    style = MaterialTheme.typography.titleLarge,
                    color = MaterialTheme.colorScheme.onSurface,
                )
                Spacer(modifier = Modifier.height(8.dp))
                Text(
                    text = stringResource(R.string.pair_body),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(modifier = Modifier.height(18.dp))
                val scanButton = Modifier.fillMaxWidth().height(52.dp)
                if (pins.isEmpty()) {
                    Button(onClick = onScan, modifier = scanButton) {
                        Text(stringResource(R.string.scan_button))
                    }
                } else {
                    OutlinedButton(onClick = onScan, modifier = scanButton) {
                        Text(stringResource(R.string.scan_button))
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(16.dp))
        PermissionChecklist(items = permissions)

        Spacer(modifier = Modifier.height(16.dp))
        ProModeCard(
            state = proState,
            onActivate = onActivatePro,
            onOpenShizuku = onOpenShizuku,
            onOpen = onOpenPro,
        )

        if (peers.isNotEmpty()) {
            Spacer(modifier = Modifier.height(28.dp))
            SectionTitle(stringResource(R.string.discovered_title))
            Text(
                text = stringResource(R.string.discovered_note),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 8.dp),
            )
            Column(
                verticalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.padding(top = 12.dp),
            ) {
                peers.take(5).forEach { peer -> PeerRow(peer) }
            }
        }
        Spacer(modifier = Modifier.height(24.dp))
    }
}

@Composable
private fun BrandHeader() {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(
            modifier = Modifier
                .size(44.dp)
                .clip(RoundedCornerShape(14.dp))
                .background(MaterialTheme.colorScheme.primaryContainer),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = "LF",
                style = MaterialTheme.typography.titleLarge,
                color = MaterialTheme.colorScheme.primary,
            )
        }
        Spacer(modifier = Modifier.width(14.dp))
        Column {
            Text(
                text = stringResource(R.string.app_name),
                style = MaterialTheme.typography.headlineSmall,
                color = MaterialTheme.colorScheme.onBackground,
            )
            Text(
                text = stringResource(R.string.tagline),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(
        text = text,
        style = MaterialTheme.typography.titleLarge,
        color = MaterialTheme.colorScheme.onBackground,
    )
}

@Composable
private fun WaitingCard(name: String, onRetry: () -> Unit) {
    Card(
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.padding(20.dp)) {
            Text(
                text = stringResource(R.string.status_waiting, name),
                style = MaterialTheme.typography.titleLarge,
                color = MaterialTheme.colorScheme.onSurface,
            )
            Spacer(modifier = Modifier.height(8.dp))
            Text(
                text = stringResource(R.string.waiting_body),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(modifier = Modifier.height(18.dp))
            OutlinedButton(
                onClick = onRetry,
                modifier = Modifier.fillMaxWidth().height(52.dp),
            ) {
                Text(stringResource(R.string.try_now))
            }
        }
    }
}

@Composable
private fun FailureCard(message: String) {
    Card(
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.error.copy(alpha = 0.12f),
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = stringResource(R.string.status_failed),
                style = MaterialTheme.typography.titleLarge,
                color = MaterialTheme.colorScheme.error,
            )
            Text(
                text = stringResource(R.string.failed_hint),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
            )
            Text(
                text = message,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun PinRow(pin: Pin, onConnect: () -> Unit) {
    Card(
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surface,
        ),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.padding(16.dp),
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = pin.name,
                    style = MaterialTheme.typography.titleLarge,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (pin.lastAddress.isNotBlank()) {
                    Text(
                        text = pin.lastAddress,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            Button(onClick = onConnect) {
                Text(stringResource(R.string.connect_button))
            }
        }
    }
}

@Composable
private fun PeerRow(peer: DiscoveredPeerInfo) {
    Card(
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surfaceVariant,
        ),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(8.dp)
                    .clip(CircleShape)
                    .background(MaterialTheme.colorScheme.secondary),
            )
            Spacer(modifier = Modifier.width(12.dp))
            Column {
                Text(
                    text = peer.name.ifBlank { "LinkForge desktop" },
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                )
                Text(
                    text = peer.addresses.firstOrNull().orEmpty(),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun ConnectingBar(label: String) {
    Box(
        modifier = Modifier.fillMaxSize(),
        contentAlignment = Alignment.BottomCenter,
    ) {
        Surface(
            color = MaterialTheme.colorScheme.surface,
            tonalElevation = 3.dp,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(modifier = Modifier.padding(20.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(18.dp),
                        strokeWidth = 2.dp,
                    )
                    Spacer(modifier = Modifier.width(12.dp))
                    Text(
                        text = "${stringResource(R.string.status_connecting)} $label".trim(),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                }
                Spacer(modifier = Modifier.height(12.dp))
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            }
        }
    }
}

private fun photoPermission(): String =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        Manifest.permission.READ_MEDIA_IMAGES
    } else {
        Manifest.permission.READ_EXTERNAL_STORAGE
    }

private fun Context.hasCameraPermission(): Boolean =
    ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) ==
        PackageManager.PERMISSION_GRANTED

private fun Context.hasNotificationPermission(): Boolean =
    Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
        ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) ==
        PackageManager.PERMISSION_GRANTED

private fun Context.hasNotificationAccess(): Boolean =
    NotificationManagerCompat.getEnabledListenerPackages(this).contains(packageName)

private fun Context.isBatteryUnrestricted(): Boolean =
    getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)

/**
 * Ask the system to leave this app alone while the phone sleeps. LinkForge
 * keeps a link to a device, a use that Android allows for this question.
 */
@SuppressLint("BatteryLife")
private fun Context.askBatteryUnrestricted() {
    try {
        startActivity(
            Intent(
                Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                Uri.parse("package:$packageName"),
            ),
        )
    } catch (_: ActivityNotFoundException) {
        startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
    }
}

/** Open the system page that grants all-files access to this app. */
private fun Context.openAllFilesSettings() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
        return
    }
    val direct = Intent(
        Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
        Uri.parse("package:$packageName"),
    )
    try {
        startActivity(direct)
    } catch (_: Exception) {
        try {
            startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
        } catch (_: Exception) {
            // The system has no such page; the folder list stays closed.
        }
    }
}
