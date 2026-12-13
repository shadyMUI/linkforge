package com.linkforge.app.ui

import android.content.Context
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.linkforge.app.R
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.suspendCancellableCoroutine

/**
 * CameraX preview plus ZXing QR decoding.
 *
 * Only Y-plane luminance reaches ZXing; frames are never stored or sent away.
 */
@Composable
fun QrScannerScreen(
    onDecoded: (String) -> Unit,
    onClose: () -> Unit,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val previewView = remember {
        PreviewView(context).apply { scaleType = PreviewView.ScaleType.FILL_CENTER }
    }
    val analyzerExecutor = remember { Executors.newSingleThreadExecutor() }
    val mainExecutor = remember { ContextCompat.getMainExecutor(context) }
    val delivered = remember { AtomicBoolean(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var provider by remember { mutableStateOf<ProcessCameraProvider?>(null) }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black),
    ) {
        AndroidView(
            factory = { previewView },
            modifier = Modifier.fillMaxSize(),
        )
        Box(
            modifier = Modifier
                .align(Alignment.Center)
                .size(240.dp)
                .border(
                    width = 2.dp,
                    color = MaterialTheme.colorScheme.primary,
                    shape = RoundedCornerShape(28.dp),
                ),
        )
        Column(
            modifier = Modifier
                .fillMaxSize()
                .safeDrawingPadding()
                .padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Surface(
                shape = RoundedCornerShape(16.dp),
                color = Color.Black.copy(alpha = 0.6f),
            ) {
                Text(
                    text = stringResource(R.string.scan_hint),
                    style = MaterialTheme.typography.bodyMedium,
                    color = Color.White,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(horizontal = 18.dp, vertical = 12.dp),
                )
            }
            Spacer(modifier = Modifier.weight(1f))
            Button(onClick = onClose) {
                Text(stringResource(R.string.close))
            }
        }
        failure?.let { message ->
            Surface(
                shape = RoundedCornerShape(16.dp),
                color = MaterialTheme.colorScheme.surface,
                modifier = Modifier.align(Alignment.Center).padding(32.dp),
            ) {
                Column(modifier = Modifier.padding(20.dp)) {
                    Text(
                        text = message,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                    Spacer(modifier = Modifier.height(8.dp))
                    TextButton(onClick = onClose) {
                        Text(stringResource(R.string.close))
                    }
                }
            }
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            provider?.unbindAll()
            analyzerExecutor.shutdown()
        }
    }

    LaunchedEffect(lifecycleOwner, previewView) {
        val cameraProvider = try {
            awaitCameraProvider(context)
        } catch (error: Exception) {
            failure = error.message ?: "Camera unavailable"
            return@LaunchedEffect
        }
        provider = cameraProvider

        val preview = Preview.Builder().build().apply {
            setSurfaceProvider(previewView.surfaceProvider)
        }
        val analysis = ImageAnalysis.Builder()
            .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
            .build()
        val reader = MultiFormatReader().apply {
            setHints(
                mapOf(
                    DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE),
                    DecodeHintType.TRY_HARDER to true,
                ),
            )
        }
        analysis.setAnalyzer(analyzerExecutor) { image ->
            try {
                if (!delivered.get()) {
                    val text = decodeQr(image, reader)
                    if (text != null && delivered.compareAndSet(false, true)) {
                        mainExecutor.execute { onDecoded(text) }
                    }
                }
            } finally {
                image.close()
            }
        }

        try {
            cameraProvider.unbindAll()
            cameraProvider.bindToLifecycle(
                lifecycleOwner,
                CameraSelector.DEFAULT_BACK_CAMERA,
                preview,
                analysis,
            )
        } catch (error: Exception) {
            failure = error.message ?: "Camera unavailable"
        }
    }
}

private suspend fun awaitCameraProvider(context: Context): ProcessCameraProvider =
    suspendCancellableCoroutine { continuation ->
        val future = ProcessCameraProvider.getInstance(context)
        future.addListener(
            {
                try {
                    continuation.resume(future.get())
                } catch (error: Exception) {
                    continuation.resumeWithException(error)
                }
            },
            ContextCompat.getMainExecutor(context),
        )
    }

private data class Luminance(val bytes: ByteArray, val width: Int, val height: Int)

private fun decodeQr(image: ImageProxy, reader: MultiFormatReader): String? {
    val luminance = luminanceFrom(image) ?: return null
    val source = PlanarYUVLuminanceSource(
        luminance.bytes,
        luminance.width,
        luminance.height,
        0,
        0,
        luminance.width,
        luminance.height,
        false,
    )
    return try {
        val result = reader.decodeWithState(BinaryBitmap(HybridBinarizer(source)))
        result.text?.takeIf { it.startsWith("linkforge://") }
    } catch (_: ReaderException) {
        null
    } finally {
        reader.reset()
    }
}

private fun luminanceFrom(image: ImageProxy): Luminance? {
    val plane = image.planes.firstOrNull() ?: return null
    val width = image.width
    val height = image.height
    if (width <= 0 || height <= 0) {
        return null
    }
    val buffer = plane.buffer.duplicate()
    val limit = buffer.limit()
    val rowStride = plane.rowStride
    val pixelStride = plane.pixelStride
    val raw = ByteArray(width * height)
    for (row in 0 until height) {
        val base = row * rowStride
        for (column in 0 until width) {
            val index = base + column * pixelStride
            if (index >= limit) {
                return null
            }
            raw[row * width + column] = buffer.get(index)
        }
    }
    return rotate(raw, width, height, image.imageInfo.rotationDegrees)
}

private fun rotate(bytes: ByteArray, width: Int, height: Int, degrees: Int): Luminance =
    when (((degrees % 360) + 360) % 360) {
        90 -> {
            val out = ByteArray(bytes.size)
            for (y in 0 until height) {
                for (x in 0 until width) {
                    out[x * height + (height - 1 - y)] = bytes[y * width + x]
                }
            }
            Luminance(out, height, width)
        }
        180 -> {
            val out = ByteArray(bytes.size)
            for (y in 0 until height) {
                for (x in 0 until width) {
                    out[(height - 1 - y) * width + (width - 1 - x)] = bytes[y * width + x]
                }
            }
            Luminance(out, width, height)
        }
        270 -> {
            val out = ByteArray(bytes.size)
            for (y in 0 until height) {
                for (x in 0 until width) {
                    out[(width - 1 - x) * height + y] = bytes[y * width + x]
                }
            }
            Luminance(out, height, width)
        }
        else -> Luminance(bytes, width, height)
    }
