package com.linkforge.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.SocketTimeoutException;

public class ConnectionLimitsTest {
    @Test
    public void openWindowsDoNotBlockNewConnections() {
        ClientGate gate = new ClientGate(1, 3);
        for (int window = 0; window < 3; window++) {
            ClientGate.Ticket ticket = gate.enter();
            assertNotNull(ticket);
            assertTrue(ticket.authenticate());
        }
        ClientGate.Ticket next = gate.enter();
        assertNotNull("a probe can still connect", next);
        assertFalse("but no further session starts", next.authenticate());
        assertNull(gate.enter());
        next.close();
        assertNotNull(gate.enter());
    }

    @Test
    public void aClosedPlaceIsGivenBackOnce() {
        ClientGate gate = new ClientGate(2, 1);
        ClientGate.Ticket session = gate.enter();
        assertTrue(session.authenticate());
        assertTrue(session.authenticate());
        session.close();
        session.close();
        ClientGate.Ticket second = gate.enter();
        assertTrue(second.authenticate());
        ClientGate.Ticket third = gate.enter();
        assertFalse(third.authenticate());
        third.close();
        assertFalse(third.authenticate());
    }

    @Test
    public void slowBytesDoNotExtendTheHelloTime() throws Exception {
        try (ServerSocket server = new ServerSocket(0, 1, InetAddress.getLoopbackAddress());
             Socket client = new Socket(server.getInetAddress(), server.getLocalPort());
             Socket accepted = server.accept()) {
            Thread sender = new Thread(() -> {
                try {
                    while (true) {
                        client.getOutputStream().write(1);
                        Thread.sleep(50);
                    }
                } catch (IOException | InterruptedException stopped) {
                    // The test is over.
                }
            });
            sender.setDaemon(true);
            sender.start();
            HelloDeadline input = new HelloDeadline(accepted, 400);
            assertThrows(SocketTimeoutException.class, () -> {
                while (input.read() >= 0) {
                    // Keep reading like the frame parser.
                }
            });
            input.lift();
            assertEquals(1, input.read());
            sender.interrupt();
        }
    }

    @Test
    public void aHelloFrameHasItsOwnSizeLimit() throws IOException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        Wire writer = new Wire(new DataInputStream(new ByteArrayInputStream(new byte[0])),
                new DataOutputStream(bytes));
        writer.write(Wire.SHELL_MESSAGE, new byte[100]);
        assertThrows(IOException.class, () -> reader(bytes).read(100));
        assertEquals(100, reader(bytes).read(101).body.length);
    }

    @Test
    public void anExceptionWithoutAMessageGivesItsType() {
        assertEquals("no codec", Main.describe(new IllegalStateException("no codec")));
        assertEquals("IllegalStateException", Main.describe(new IllegalStateException()));
    }

    private static Wire reader(ByteArrayOutputStream bytes) {
        return new Wire(new DataInputStream(new ByteArrayInputStream(bytes.toByteArray())),
                new DataOutputStream(new ByteArrayOutputStream()));
    }
}
