package com.linkforge.shell.encoder;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

public class EncoderConfigTest {
    @Test
    public void theDisplayFillsWholeVideoBlocks() {
        EncoderConfig phone = new EncoderConfig("s", "app", 1080, 2400, 440, 60, 8000, false, true);
        assertEquals(1088, phone.width);
        assertEquals(2400, phone.height);
        assertEquals(16, EncoderConfig.alignUp(0));
    }
}
