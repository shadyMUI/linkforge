package com.linkforge.shell.encoder;

import android.media.MediaFormat;

/** HEVC variant of {@link H264Encoder}. The drain path is identical. */
public final class HevcEncoder extends H264Encoder {
    public HevcEncoder(EncoderConfig config) {
        super(config);
    }

    @Override
    public String mimeType() {
        return MediaFormat.MIMETYPE_VIDEO_HEVC;
    }
}
