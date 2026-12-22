package com.linkforge.shell.encoder;

import android.media.MediaCodec;
import android.media.MediaFormat;
import android.os.Bundle;
import android.view.Surface;

import com.linkforge.shell.util.Logs;

import java.io.IOException;

/**
 * Surface-input H.264 encoder.
 *
 * The virtual display renders into {@link #surface()}; the codec turns those
 * frames into Annex-B NAL units with low-latency settings.
 */
public class H264Encoder {
    protected final EncoderConfig config;
    protected MediaCodec codec;
    private Surface surface;

    public H264Encoder(EncoderConfig config) {
        this.config = config;
    }

    public String mimeType() {
        return MediaFormat.MIMETYPE_VIDEO_AVC;
    }

    public void start() throws IOException {
        codec = MediaCodec.createEncoderByType(mimeType());
        codec.configure(config.toFormat(), null, null, MediaCodec.CONFIGURE_FLAG_ENCODE);
        surface = codec.createInputSurface();
        codec.start();
    }

    public Surface surface() {
        return surface;
    }

    public MediaCodec codec() {
        return codec;
    }

    public int width() {
        return config.width;
    }

    public int height() {
        return config.height;
    }

    public void requestKeyFrame() {
        Bundle parameters = new Bundle();
        parameters.putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0);
        setParameters(parameters);
    }

    public void setBitrate(int bitrateKbps) {
        Bundle parameters = new Bundle();
        parameters.putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, bitrateKbps * 1000);
        setParameters(parameters);
    }

    /**
     * A codec in the error state refuses parameters. The drain thread sees the
     * same error and ends the window, so it is only logged here.
     */
    private void setParameters(Bundle parameters) {
        MediaCodec current = codec;
        if (current == null) {
            return;
        }
        try {
            current.setParameters(parameters);
        } catch (IllegalStateException error) {
            Logs.warn("encoder parameters refused: " + error.getMessage());
        }
    }

    public void stop() {
        if (codec == null) {
            return;
        }
        try {
            codec.stop();
        } catch (IllegalStateException error) {
            Logs.warn("encoder stop: " + error.getMessage());
        }
        codec.release();
        codec = null;
        if (surface != null) {
            surface.release();
            surface = null;
        }
    }
}
