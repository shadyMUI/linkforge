package com.linkforge.shell.encoder;

import android.media.MediaCodecInfo;
import android.media.MediaFormat;

/** Immutable encoder setup for one display session. */
public final class EncoderConfig {
    public final String sessionId;
    public final String appPackage;
    public final int width;
    public final int height;
    public final int dpi;
    public final int fps;
    public final int bitrateKbps;
    public final boolean hevc;
    public final boolean launchApp;

    public EncoderConfig(String sessionId, String appPackage, int width, int height, int dpi,
                         int fps, int bitrateKbps, boolean hevc, boolean launchApp) {
        this.sessionId = sessionId;
        this.appPackage = appPackage == null ? "" : appPackage;
        this.width = alignUp(width);
        this.height = alignUp(height);
        this.dpi = dpi <= 0 ? 420 : dpi;
        this.fps = fps == 30 || fps == 60 || fps == 90 ? fps : 60;
        this.bitrateKbps = Math.max(1000, bitrateKbps);
        this.hevc = hevc;
        this.launchApp = launchApp;
    }

    /**
     * H.264 codes blocks of 16 pixels. A display of another size gets padding
     * that the desktop shows as a green strip, so the display grows instead.
     */
    static int alignUp(int value) {
        return (Math.max(16, value) + 15) / 16 * 16;
    }

    public String mimeType() {
        return hevc ? MediaFormat.MIMETYPE_VIDEO_HEVC : MediaFormat.MIMETYPE_VIDEO_AVC;
    }

    public MediaFormat toFormat() {
        MediaFormat format = MediaFormat.createVideoFormat(mimeType(), width, height);
        format.setInteger(MediaFormat.KEY_COLOR_FORMAT,
                MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface);
        format.setInteger(MediaFormat.KEY_BIT_RATE, bitrateKbps * 1000);
        format.setInteger(MediaFormat.KEY_FRAME_RATE, fps);
        format.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1);
        format.setInteger(MediaFormat.KEY_PRIORITY, 0);
        // Match the proven app-side encoder: no latency or bitrate-mode
        // overrides. With KEY_LATENCY the shell stream stopped after two
        // frames in the desktop decoder.
        format.setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, fps);
        format.setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 100_000L);
        if (hevc) {
            format.setInteger(MediaFormat.KEY_PROFILE,
                    MediaCodecInfo.CodecProfileLevel.HEVCProfileMain);
        } else {
            // Baseline has no B-frames, so the stream can be fed to the
            // desktop decoder in presentation order. The app makes repeated
            // surface timestamps strictly increasing.
            format.setInteger(MediaFormat.KEY_PROFILE,
                    MediaCodecInfo.CodecProfileLevel.AVCProfileBaseline);
        }
        return format;
    }
}
