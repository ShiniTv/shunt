package com.veloz;

/**
 * Binary framing constants matching `crates/veloz-net/src/lib.rs` (14-byte header).
 */
public final class Protocol {
    public static final int HEADER_SIZE = 14;

    public static final byte STREAM_VIDEO = 1;
    public static final byte STREAM_AUDIO = 2;
    public static final byte STREAM_CONTROL = 3;

    public static final byte FLAG_KEYFRAME = 0x01;

    // Control messages (Windows -> Android)
    public static final byte CMD_TOUCH = 1;
    public static final byte CMD_KEY = 2;
    public static final byte CMD_TEXT = 3;
    public static final byte CMD_SET_SCREEN_POWER = 4;
    public static final byte CMD_REQUEST_KEYFRAME = 5;

    private Protocol() {}
}
