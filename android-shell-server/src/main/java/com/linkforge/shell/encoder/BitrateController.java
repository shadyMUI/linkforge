package com.linkforge.shell.encoder;

/**
 * Adaptive bitrate for one display session.
 *
 * The controller lowers the target by 10 % when the socket drops frames and
 * raises it by 5 % per stable second. It never goes below half of the
 * requested bitrate and never above twice that value.
 */
public final class BitrateController {
    private final int minimumKbps;
    private final int maximumKbps;
    private int currentKbps;

    public BitrateController(int requestedKbps) {
        this.minimumKbps = Math.max(500, requestedKbps / 2);
        this.maximumKbps = Math.max(minimumKbps + 1, requestedKbps * 2);
        this.currentKbps = Math.max(minimumKbps, Math.min(maximumKbps, requestedKbps));
    }

    public int currentKbps() {
        return currentKbps;
    }

    /** Called once per second with the number of frames the ring dropped. */
    public int observe(long droppedFrames) {
        if (droppedFrames > 0) {
            currentKbps = Math.max(minimumKbps, currentKbps - (currentKbps / 10));
        } else {
            currentKbps = Math.min(maximumKbps, currentKbps + (currentKbps / 20));
        }
        return currentKbps;
    }

    /** Set by a `SetBitrate` message from the companion. */
    public int set(int bitrateKbps) {
        currentKbps = Math.max(minimumKbps, Math.min(maximumKbps, bitrateKbps));
        return currentKbps;
    }
}
