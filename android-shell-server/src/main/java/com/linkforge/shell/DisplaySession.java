package com.linkforge.shell;

import android.content.Context;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.media.MediaCodec;
import android.media.MediaFormat;
import android.view.Display;

import com.linkforge.shell.apps.AppLauncher;
import com.linkforge.shell.encoder.BitrateController;
import com.linkforge.shell.encoder.EncoderConfig;
import com.linkforge.shell.encoder.H264Encoder;
import com.linkforge.shell.encoder.HevcEncoder;
import com.linkforge.shell.input.InputInjector;
import com.linkforge.shell.input.InputPacket;
import com.linkforge.shell.util.Logs;
import com.linkforge.shell.util.RingBuffer;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.Consumer;

/**
 * One virtual display and its encoder.
 *
 * The encoder's input surface is the virtual display's content surface. A
 * drain thread turns codec output into `VIDEO_NAL` frames, a writer thread
 * sends them, and the ring drops the oldest frame when the socket is slow.
 */
public final class DisplaySession implements AutoCloseable {
    private static final int CODEC_H264 = 1;
    private static final int CODEC_HEVC = 2;

    private final Context context;
    private final EncoderConfig config;
    private final Wire wire;
    private final DisplayManager displayManager;
    private final InputInjector injector;
    private final Consumer<String> onFailed;
    private final RingBuffer<VideoFrame> frames = new RingBuffer<>(8);
    private final BitrateController bitrate;
    private final AtomicInteger frameCount = new AtomicInteger();
    private final AtomicLong encodedBytes = new AtomicLong();
    private final AtomicLong encodeNanos = new AtomicLong();

    private H264Encoder encoder;
    private VirtualDisplay display;
    private Thread drainThread;
    private Thread writerThread;
    private Thread statsThread;
    private Thread keepaliveThread;
    private volatile boolean running;
    private volatile boolean configSent;
    private byte[] csd;
    private int profileIdc;
    private int lastTargetKbps;
    private boolean powerHeld;

    /** {@code onFailed} gets the reason when a running session breaks. */
    public DisplaySession(Context context, EncoderConfig config, Wire wire,
                          DisplayManager displayManager, InputInjector injector,
                          Consumer<String> onFailed) {
        this.context = context;
        this.config = config;
        this.wire = wire;
        this.displayManager = displayManager;
        this.injector = injector;
        this.onFailed = onFailed;
        this.bitrate = new BitrateController(config.bitrateKbps);
        this.lastTargetKbps = config.bitrateKbps;
    }

    public void start() throws IOException {
        encoder = config.hevc ? new HevcEncoder(config) : new H264Encoder(config);
        encoder.start();
        VirtualDisplaySpec spec = new VirtualDisplaySpec(
                "linkforge-" + config.sessionId, config.width, config.height, config.dpi,
                !config.appPackage.isEmpty());
        display = DisplayFactory.create(displayManager, spec, encoder.surface());
        if (display == null) {
            encoder.stop();
            throw new IOException("cannot create the virtual display");
        }
        running = true;
        ScreenPower.acquire();
        powerHeld = true;
        if (config.launchApp && !config.appPackage.isEmpty()) {
            if (!AppLauncher.launch(context, config.appPackage, displayId())) {
                // An empty display draws nothing: without this error the
                // desktop would wait for a picture until its timeout.
                throw new IOException("the phone refused to open " + config.appPackage);
            }
        }
        writerThread = startThread("lf-writer", this::writeLoop);
        drainThread = startThread("lf-drain", this::drainLoop);
        statsThread = startThread("lf-stats", this::statsLoop);
        keepaliveThread = startThread("lf-keepalive", this::keepaliveLoop);
        Logs.info("display " + displayId() + " started at "
                + config.width + "x" + config.height + " @" + config.fps);
    }

    public int displayId() {
        return display == null ? 0 : display.getDisplay().getDisplayId();
    }

    /**
     * Display that gets keys and text. A copy of the phone screen has no
     * focused window, so Android drops the keys sent to it. Touch is different:
     * Android passes it on to the screen below.
     */
    public int keyDisplayId() {
        return keyDisplayId(config.appPackage, displayId());
    }

    static int keyDisplayId(String appPackage, int displayId) {
        return appPackage.isEmpty() ? Display.DEFAULT_DISPLAY : displayId;
    }

    public int width() {
        return config.width;
    }

    public int height() {
        return config.height;
    }

    public int bitrateKbps() {
        return bitrate.currentKbps();
    }

    public void inject(InputPacket packet) {
        injector.inject(packet, displayId(), config.dpi);
    }

    public void setBitrate(int bitrateKbps, int maxFps, boolean keyframeNow) {
        int target = bitrate.set(bitrateKbps);
        if (encoder != null) {
            encoder.setBitrate(target);
            if (keyframeNow) {
                encoder.requestKeyFrame();
            }
        }
    }

    @Override
    public void close() {
        running = false;
        frames.clear();
        join(drainThread);
        join(writerThread);
        join(statsThread);
        join(keepaliveThread);
        if (display != null) {
            display.release();
            display = null;
        }
        if (encoder != null) {
            encoder.stop();
            encoder = null;
        }
        if (powerHeld) {
            powerHeld = false;
            ScreenPower.release(injector);
        }
        Logs.info("display closed");
    }

    private Thread startThread(String name, Runnable body) {
        Thread thread = new Thread(() -> {
            try {
                body.run();
            } catch (RuntimeException error) {
                // An uncaught exception would end the process and with it
                // every other window.
                fail(name, error);
            }
        }, name);
        thread.setDaemon(true);
        thread.start();
        return thread;
    }

    /** End this window and tell the companion why. The server keeps running. */
    private void fail(String part, RuntimeException error) {
        if (!running) {
            // The session is closing; a stopped codec throws on purpose.
            return;
        }
        running = false;
        Logs.error("display session failed in " + part, error);
        onFailed.accept("the video encoder stopped: " + Main.describe(error));
    }

    private void drainLoop() {
        MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        while (running) {
            H264Encoder current = encoder;
            if (current == null) {
                break;
            }
            int index = current.codec().dequeueOutputBuffer(info, 10_000);
            if (index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                readCsd(current.codec().getOutputFormat());
                continue;
            }
            if (index < 0) {
                continue;
            }
            long started = System.nanoTime();
            try {
                ByteBuffer buffer = current.codec().getOutputBuffer(index);
                if (buffer != null && info.size > 0) {
                    byte[] data = new byte[info.size];
                    buffer.position(info.offset);
                    buffer.get(data);
                    if ((info.flags & MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0) {
                        readCsdFromNal(data);
                    } else if (ensureConfig()) {
                        frames.offer(new VideoFrame(info.presentationTimeUs, info.flags, data));
                        frameCount.incrementAndGet();
                        encodedBytes.addAndGet(data.length);
                    }
                }
            } finally {
                current.codec().releaseOutputBuffer(index, false);
                encodeNanos.addAndGet(System.nanoTime() - started);
            }
        }
    }

    private void writeLoop() {
        while (running) {
            VideoFrame frame = frames.poll();
            if (frame == null) {
                sleep(2);
                continue;
            }
            try {
                wire.writeVideoNal(frame.ptsUs, frame.flags, frame.data);
            } catch (IOException error) {
                Logs.warn("video write failed: " + error.getMessage());
                running = false;
                break;
            }
        }
    }

    private void statsLoop() {
        while (running) {
            sleep(1000);
            if (!running) {
                break;
            }
            int fps = frameCount.getAndSet(0);
            int bytes = (int) Math.min(Integer.MAX_VALUE, encodedBytes.getAndSet(0));
            int bitrateKbps = bytes * 8 / 1000;
            long dropped = frames.takeDropped();
            int target = bitrate.observe(dropped);
            H264Encoder current = encoder;
            if (current != null && target != lastTargetKbps) {
                current.setBitrate(target);
                lastTargetKbps = target;
            }
            int encodeMs = (int) (encodeNanos.getAndSet(0) / 1_000_000L / Math.max(1, fps));
            try {
                wire.writeStats(fps, bitrateKbps, (int) Math.min(Integer.MAX_VALUE, dropped),
                        encodeMs);
            } catch (IOException error) {
                running = false;
                break;
            }
        }
    }

    private void keepaliveLoop() {
        while (running) {
            sleep(5000);
            if (!running) {
                break;
            }
            try {
                wire.writeKeepalive();
            } catch (IOException error) {
                running = false;
                break;
            }
        }
    }

    private boolean ensureConfig() {
        if (configSent) {
            return true;
        }
        H264Encoder current = encoder;
        if (current == null) {
            return false;
        }
        readCsd(current.codec().getOutputFormat());
        return configSent;
    }

    private void readCsd(MediaFormat format) {
        ByteArrayOutputStream block = new ByteArrayOutputStream();
        for (int index = 0; ; index++) {
            String key = "csd-" + index;
            if (!format.containsKey(key)) {
                break;
            }
            ByteBuffer buffer = format.getByteBuffer(key);
            if (buffer == null) {
                continue;
            }
            byte[] raw = new byte[buffer.remaining()];
            buffer.get(raw);
            appendLengthPrefixed(block, splitAnnexB(raw));
        }
        if (block.size() == 0) {
            return;
        }
        csd = block.toByteArray();
        profileIdc = format.containsKey(MediaFormat.KEY_PROFILE)
                ? mapProfile(format.getInteger(MediaFormat.KEY_PROFILE))
                : 0;
        sendConfig();
    }

    private void readCsdFromNal(byte[] annexB) {
        ByteArrayOutputStream block = new ByteArrayOutputStream();
        appendLengthPrefixed(block, splitAnnexB(annexB));
        if (block.size() == 0) {
            return;
        }
        csd = block.toByteArray();
        sendConfig();
    }

    private void sendConfig() {
        if (configSent || csd == null) {
            return;
        }
        try {
            wire.writeVideoConfig(config.hevc ? CODEC_HEVC : CODEC_H264, profileIdc,
                    config.width, config.height, config.fps, 0, bitrate.currentKbps(), csd);
            configSent = true;
        } catch (IOException error) {
            Logs.warn("cannot send VIDEO_CONFIG: " + error.getMessage());
            running = false;
        }
    }

    private int mapProfile(int androidProfile) {
        if (config.hevc) {
            return androidProfile;
        }
        switch (androidProfile) {
            case 1:
                return 66;
            case 2:
                return 77;
            case 8:
                return 100;
            default:
                return 0;
        }
    }

    private static void appendLengthPrefixed(ByteArrayOutputStream target, List<byte[]> nals) {
        for (byte[] nal : nals) {
            if (nal.length == 0 || nal.length > 0xFFFF) {
                continue;
            }
            target.write(nal.length & 0xFF);
            target.write((nal.length >>> 8) & 0xFF);
            target.write(nal, 0, nal.length);
        }
    }

    /** Split an Annex-B buffer into NAL units without start codes. */
    static List<byte[]> splitAnnexB(byte[] data) {
        List<byte[]> nals = new ArrayList<>();
        int index = 0;
        int start = -1;
        while (index + 2 < data.length) {
            if (data[index] == 0 && data[index + 1] == 0 && data[index + 2] == 1) {
                if (start >= 0) {
                    int end = index;
                    while (end > start && data[end - 1] == 0) {
                        end--;
                    }
                    if (end > start) {
                        byte[] nal = new byte[end - start];
                        System.arraycopy(data, start, nal, 0, nal.length);
                        nals.add(nal);
                    }
                }
                index += 3;
                start = index;
            } else {
                index++;
            }
        }
        if (start >= 0 && start < data.length) {
            byte[] nal = new byte[data.length - start];
            System.arraycopy(data, start, nal, 0, nal.length);
            if (nal.length > 0) {
                nals.add(nal);
            }
        }
        return nals;
    }

    private static void sleep(long millis) {
        try {
            Thread.sleep(millis);
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
        }
    }

    private static void join(Thread thread) {
        if (thread == null) {
            return;
        }
        try {
            thread.join(500);
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
        }
    }

    /** One encoded access unit. */
    private static final class VideoFrame {
        final long ptsUs;
        final int flags;
        final byte[] data;

        VideoFrame(long ptsUs, int flags, byte[] data) {
            this.ptsUs = ptsUs;
            this.flags = flags;
            this.data = data;
        }
    }
}
