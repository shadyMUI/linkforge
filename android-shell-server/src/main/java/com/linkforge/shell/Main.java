package com.linkforge.shell;

import android.content.Context;
import android.hardware.display.DisplayManager;
import android.hardware.input.InputManager;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.os.Build;
import android.os.Looper;
import android.os.Process;
import android.util.DisplayMetrics;
import android.view.WindowManager;

import com.linkforge.shell.clipboard.ClipboardBridge;
import com.linkforge.shell.encoder.EncoderConfig;
import com.linkforge.shell.input.InputInjector;
import com.linkforge.shell.input.InputPacket;
import com.linkforge.shell.util.Logs;

import java.io.Closeable;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Arrays;

/**
 * Entry point of the UID 2000 shell server.
 *
 * Started by the desktop over ADB:
 * {@code CLASSPATH=/data/local/tmp/linkforge-shell.dex app_process /system/bin
 * com.linkforge.shell.Main --token <64 hex>}.
 *
 * The companion app connects to the abstract socket `linkforge_shell` and must
 * send {@code ShellHello.token} first. Every later frame is handled here.
 */
public final class Main {
    private static final String SOCKET_NAME = "linkforge_shell";
    // SELinux blocks an app's connect to a shell-created abstract socket, so
    // the companion uses loopback TCP. The port is loopback-only and the
    // 256-bit token still authenticates every connection.
    private static final int TCP_PORT = 27183;
    private static final int PROTOCOL_VERSION = 1;
    // A local app can open loopback connections; bound the threads, the time
    // and the memory a connection gets before it sends its ShellHello token.
    private static final int MAX_PENDING_CLIENTS = 8;
    private static final int MAX_SESSIONS = 32;
    private static final int HELLO_TIMEOUT_MS = 10_000;
    private static final int MAX_HELLO = 4096;
    private static final ClientGate GATE = new ClientGate(MAX_PENDING_CLIENTS, MAX_SESSIONS);

    private static final int ERROR_AUTH = 2;
    private static final int ERROR_BUSY = 10;
    private static final int ERROR_INTERNAL = 16;
    private static final int STATUS_OK = 1;

    private Main() {
    }

    @SuppressWarnings("deprecation")
    public static void main(String[] args) {
        String token = parseToken(args);
        if (token == null) {
            Logs.error("missing or invalid --token", null);
            return;
        }
        if (Arrays.asList(args).contains("--exit-with-stdin")) {
            exitWithStdin();
        }
        try {
            Looper.prepareMainLooper();
            Context context = systemContext();
            serve(context, token);
        } catch (Throwable error) {
            Logs.error("shell server stopped", error);
        }
    }

    /**
     * End this process when its standard input closes. Shizuku holds the other
     * end, so the server cannot outlive it and keep the port.
     */
    private static void exitWithStdin() {
        Thread thread = new Thread(() -> {
            try {
                while (System.in.read() != -1) {
                    // Nothing is sent after the token.
                }
            } catch (IOException error) {
                Logs.warn("standard input failed: " + error.getMessage());
            }
            Logs.info("the owner is gone; stopping");
            System.exit(0);
        }, "lf-owner");
        thread.setDaemon(true);
        thread.start();
    }

    /**
     * Run the shell server inside an existing privileged process, such as a
     * Shizuku UserService. The caller supplies the context and keeps the
     * process alive; this method blocks like {@link #main(String[])}.
     */
    public static void serveInProcess(Context context, String token) throws IOException {
        if (token == null || !token.matches("[0-9a-fA-F]{64}")) {
            throw new IllegalArgumentException("invalid token");
        }
        serve(context, token);
    }

    private static void serve(Context context, String token) throws IOException {
        startTcpServer(context, token);
        try (LocalServerSocket server = new LocalServerSocket(SOCKET_NAME)) {
            Logs.info("listening on " + SOCKET_NAME + " as uid " + Process.myUid());
            while (true) {
                LocalSocket socket = server.accept();
                serveClient(context, socket, token,
                        socket.getInputStream(), socket.getOutputStream(), null, null);
            }
        } catch (IOException error) {
            // The companion app uses loopback TCP. Keep it alive even when
            // SELinux refuses the abstract socket in this process.
            Logs.warn("abstract socket unavailable: " + error.getMessage());
            try {
                Thread.sleep(Long.MAX_VALUE);
            } catch (InterruptedException interrupted) {
                Thread.currentThread().interrupt();
            }
        }
    }

    /** Loopback TCP listener for the companion app. */
    private static void startTcpServer(Context context, String token) throws IOException {
        ServerSocket server = new ServerSocket(TCP_PORT, 4, InetAddress.getByName("127.0.0.1"));
        Thread thread = new Thread(() -> {
            try (server) {
                Logs.info("tcp listening on 127.0.0.1:" + TCP_PORT);
                while (true) {
                    Socket socket = server.accept();
                    ClientGate.Ticket ticket = GATE.enter();
                    if (ticket == null) {
                        Logs.warn("too many connections without a token; refused one");
                        try {
                            socket.close();
                        } catch (IOException ignored) {
                            // The socket is already gone.
                        }
                        continue;
                    }
                    Thread client = new Thread(() -> {
                        try (ticket) {
                            HelloDeadline input = new HelloDeadline(socket, HELLO_TIMEOUT_MS);
                            serveClient(context, socket, token,
                                    input, socket.getOutputStream(), input, ticket);
                        } catch (IOException error) {
                            Logs.warn("tcp client failed: " + error.getMessage());
                        }
                    }, "lf-tcp-client");
                    client.setDaemon(true);
                    client.start();
                }
            } catch (IOException error) {
                Logs.warn("tcp server stopped: " + error.getMessage());
            }
        }, "lf-tcp-accept");
        thread.setDaemon(true);
        thread.start();
    }

    private static void serveClient(Context context, Closeable socket, String token,
                                    InputStream input, OutputStream output,
                                    HelloDeadline deadline, ClientGate.Ticket ticket) {
        try {
            handle(context, socket, input, output, token, deadline, ticket);
        } catch (IOException error) {
            Logs.warn("companion disconnected: " + error.getMessage());
        } catch (Throwable error) {
            Logs.error("session failed", error);
        } finally {
            try {
                socket.close();
            } catch (IOException ignored) {
                // The socket is already gone.
            }
        }
    }

    private static void handle(Context context, Closeable socket, InputStream input,
                               OutputStream output, String token, HelloDeadline deadline,
                               ClientGate.Ticket ticket) throws Exception {
        Wire wire = new Wire(new DataInputStream(input), new DataOutputStream(output));

        Wire.Frame first = wire.read(MAX_HELLO);
        if (first.type != Wire.SHELL_MESSAGE) {
            wire.writeShellMessage(error(ERROR_AUTH, "ShellHello must be the first frame"));
            return;
        }
        byte[] helloBody = unwrapHello(first.body);
        Hello hello = helloBody == null ? null : parseHello(helloBody);
        if (hello == null || !MessageDigest.isEqual(
                hello.token.getBytes(StandardCharsets.UTF_8),
                token.getBytes(StandardCharsets.UTF_8))) {
            Logs.warn("token rejected: got "
                    + (hello == null ? -1 : hello.token.length()) + " bytes");
            wire.writeShellMessage(error(ERROR_AUTH, "token rejected"));
            return;
        }
        if (ticket != null && !ticket.authenticate()) {
            Logs.warn("too many open Pro windows; refused one");
            wire.writeShellMessage(error(ERROR_BUSY,
                    "too many Pro windows are open, close one and try again"));
            return;
        }
        wire.writeShellMessage(helloAck());
        if (deadline != null) {
            deadline.lift();
        }

        // The clipboard service also checks the package owner uid.
        Context displayContext = context.createPackageContext("com.android.shell", 0);
        forcePackageName(displayContext, "com.android.shell");
        ClipboardBridge clipboard = new ClipboardBridge(displayContext);
        InputManager inputManager = (InputManager) context.getSystemService("input");
        if (inputManager == null) {
            wire.writeShellMessage(error(ERROR_INTERNAL, "no InputManager"));
            return;
        }
        InputInjector injector = new InputInjector(inputManager);
        // The system context's package is `android` (uid 1000). Android 14
        // checks that the display package owns the caller uid, so use the
        // shell package (uid 2000) instead.
        DisplayManager displayManager =
                (DisplayManager) displayContext.getSystemService(Context.DISPLAY_SERVICE);
        DisplaySession session = null;
        try {
            while (true) {
                Wire.Frame frame = wire.read();
                if (frame.type == Wire.INPUT_PACKET) {
                    InputPacket packet = InputPacket.parse(frame.body);
                    if (packet != null && session != null) {
                        session.inject(packet);
                    }
                    continue;
                }
                if (frame.type != Wire.SHELL_MESSAGE) {
                    continue;
                }
                Proto.Reader reader = new Proto.Reader(frame.body);
                int field;
                while ((field = reader.nextTag()) != 0) {
                    switch (field) {
                        case Proto.Fields.HELLO:
                            reader.skip();
                            break;
                        case Proto.Fields.KEY_INPUT:
                            KeyInput key = parseKey(reader.readBytes());
                            if (session != null && key != null) {
                                injector.injectKey(key.keycode, key.down, key.metaState,
                                        session.keyDisplayId());
                            }
                            break;
                        case Proto.Fields.TEXT_INPUT:
                            TextInput text = parseText(reader.readBytes());
                            if (session != null && text != null) {
                                injector.injectText(text.text, session.keyDisplayId());
                            }
                            break;
                        case Proto.Fields.SCREEN_POWER:
                            boolean off = parseScreenPower(reader.readBytes());
                            String problem = ScreenPower.set(injector, off);
                            if (!problem.isEmpty()) {
                                Logs.warn("screen power: " + problem);
                            }
                            break;
                        case Proto.Fields.CREATE_DISPLAY:
                            CreateRequest request = parseCreate(reader.readBytes());
                            if (session != null) {
                                session.close();
                                session = null;
                            }
                            if (request == null) {
                                wire.writeShellMessage(error(ERROR_INTERNAL, "bad request"));
                                break;
                            }
                            int[] size = realSize(context);
                            int width = request.width > 0 ? request.width : size[0];
                            int height = request.height > 0 ? request.height : size[1];
                            EncoderConfig config = new EncoderConfig(
                                    request.sessionId, request.appPackage, width, height,
                                    request.dpi, request.maxFps, request.bitrateKbps,
                                    request.codec == 2, request.launchApp);
                            // The shell package owns uid 2000: Android 14+
                            // checks this for startActivity on a display.
                            session = new DisplaySession(
                                    displayContext, config, wire, displayManager, injector,
                                    reason -> endClient(wire, socket, reason));
                            try {
                                session.start();
                                wire.writeShellMessage(createDisplayResponse(request.sessionId,
                                        session, request.codec));
                            } catch (IOException | RuntimeException error) {
                                // The codec and the display report a refused
                                // size or a used-up limit with unchecked
                                // exceptions.
                                Logs.error("cannot start the display", error);
                                session.close();
                                session = null;
                                wire.writeShellMessage(error(ERROR_INTERNAL, describe(error)));
                            }
                            break;
                        case Proto.Fields.SET_BITRATE:
                            SetBitrate bitrate = parseSetBitrate(reader.readBytes());
                            if (session != null && bitrate != null) {
                                session.setBitrate(
                                        bitrate.bitrateKbps, bitrate.maxFps, bitrate.keyframeNow);
                            }
                            break;
                        case Proto.Fields.DESTROY_DISPLAY:
                            reader.skip();
                            if (session != null) {
                                session.close();
                                session = null;
                            }
                            break;
                        case Proto.Fields.CLIPBOARD:
                            ClipboardEvent clipboardEvent =
                                    parseClipboard(reader.readBytes());
                            if (clipboardEvent != null && clipboardEvent.text != null) {
                                clipboard.writeText(clipboardEvent.text, clipboardEvent.sensitive);
                            }
                            break;
                        case Proto.Fields.PING:
                            Proto.Writer pong = new Proto.Writer();
                            Proto.Writer body = new Proto.Writer();
                            body.varint(1, System.currentTimeMillis());
                            body.varint(2, readPing(reader.readBytes()));
                            pong.message(Proto.Fields.PONG, body);
                            wire.writeShellMessage(pong.toByteArray());
                            break;
                        default:
                            reader.skip();
                            break;
                    }
                }
            }
        } finally {
            if (session != null) {
                session.close();
            }
        }
    }

    /** Send the reason a window broke, then close its connection. */
    private static void endClient(Wire wire, Closeable socket, String reason) {
        try {
            wire.writeShellMessage(error(ERROR_INTERNAL, reason));
        } catch (IOException error) {
            Logs.warn("cannot send the reason: " + error.getMessage());
        }
        try {
            // The reader of this connection stops and closes the session.
            socket.close();
        } catch (IOException ignored) {
            // The socket is already gone.
        }
    }

    /** The message of an exception, or its type when it has none. */
    static String describe(Exception error) {
        String message = error.getMessage();
        return message == null || message.isEmpty() ? error.getClass().getSimpleName() : message;
    }

    private static byte[] helloAck() {
        Proto.Writer ack = new Proto.Writer();
        ack.varint(1, 1);
        ack.varint(3, Build.VERSION.SDK_INT);
        ack.varint(4, Process.myUid());
        ack.packed(5, Proto.PRO_CAPABILITIES);
        Proto.Writer shell = new Proto.Writer();
        shell.message(Proto.Fields.HELLO_ACK, ack);
        return shell.toByteArray();
    }

    private static byte[] createDisplayResponse(String sessionId, DisplaySession session,
                                                int requestedCodec) {
        Proto.Writer status = new Proto.Writer();
        status.varint(1, STATUS_OK);
        Proto.Writer response = new Proto.Writer();
        response.string(1, sessionId);
        response.string(2, Integer.toString(session.displayId()));
        response.varint(3, session.width());
        response.varint(4, session.height());
        response.varint(5, requestedCodec);
        response.message(6, status);
        Proto.Writer shell = new Proto.Writer();
        shell.message(Proto.Fields.CREATE_DISPLAY_RESPONSE, response);
        return shell.toByteArray();
    }

    private static byte[] error(int code, String message) {
        Proto.Writer status = new Proto.Writer();
        status.varint(1, code);
        status.string(2, message == null ? "" : message);
        Proto.Writer body = new Proto.Writer();
        body.message(1, status);
        body.string(2, "shell");
        Proto.Writer shell = new Proto.Writer();
        shell.message(Proto.Fields.ERROR, body);
        return shell.toByteArray();
    }

    private static String parseToken(String[] args) {
        for (int index = 0; index + 1 < args.length; index++) {
            if ("--token".equals(args[index])) {
                String token = args[index + 1];
                if (token.length() == 64 && token.matches("[0-9a-fA-F]{64}")) {
                    return token;
                }
                return null;
            }
        }
        return null;
    }

    /**
     * Android 14+ checks that the package that starts an activity on a display
     * owns the caller uid. A context made with createPackageContext keeps the
     * system context's base package ("android"), so set the package fields to
     * `com.android.shell` (uid 2000 calls it).
     */
    private static void forcePackageName(Context context, String packageName) {
        try {
            for (String name : new String[]{"mBasePackageName", "mOpPackageName"}) {
                Field field = context.getClass().getDeclaredField(name);
                field.setAccessible(true);
                field.set(context, packageName);
            }
            Logs.info("display context package=" + context.getPackageName()
                    + " op=" + context.getOpPackageName());
        } catch (ReflectiveOperationException | RuntimeException error) {
            Logs.warn("cannot set the display context package: " + error.getMessage());
        }
    }

    private static Context systemContext() throws Exception {
        Class<?> activityThread = Class.forName("android.app.ActivityThread");
        Method systemMain = activityThread.getMethod("systemMain");
        Object thread = systemMain.invoke(null);
        Method getSystemContext = activityThread.getMethod("getSystemContext");
        return (Context) getSystemContext.invoke(thread);
    }

    @SuppressWarnings("deprecation")
    private static int[] realSize(Context context) {
        WindowManager manager =
                (WindowManager) context.getSystemService(Context.WINDOW_SERVICE);
        DisplayMetrics metrics = new DisplayMetrics();
        manager.getDefaultDisplay().getRealMetrics(metrics);
        return new int[]{metrics.widthPixels, metrics.heightPixels};
    }

    /** The first frame is a `ShellMessage` whose field 1 is the hello. */
    private static byte[] unwrapHello(byte[] body) {
        Proto.Reader reader = new Proto.Reader(body);
        while (reader.hasMore()) {
            int field = reader.nextTag();
            if (field == 0) {
                break;
            }
            if (field == Proto.Fields.HELLO) {
                return reader.readBytes();
            }
            reader.skip();
        }
        return null;
    }

    private static Hello parseHello(byte[] body) {
        Hello hello = new Hello();
        Proto.Reader reader = new Proto.Reader(body);
        while (reader.hasMore()) {
            int field = reader.nextTag();
            if (field == 0) {
                break;
            }
            switch (field) {
                case 1:
                    hello.token = reader.readString();
                    break;
                case 2:
                    hello.companionFingerprint = reader.readString();
                    break;
                case 4:
                    hello.protocolVersion = (int) reader.readVarint();
                    break;
                default:
                    reader.skip();
                    break;
            }
        }
        if (hello.protocolVersion != 0 && hello.protocolVersion != PROTOCOL_VERSION) {
            return null;
        }
        return hello;
    }

    private static long readPing(byte[] body) {
        Proto.Reader reader = new Proto.Reader(body);
        while (reader.hasMore()) {
            int field = reader.nextTag();
            if (field == 1) {
                return reader.readVarint();
            }
            if (field == 0) {
                break;
            }
            reader.skip();
        }
        return 0;
    }

    private static CreateRequest parseCreate(byte[] body) {
        CreateRequest request = new CreateRequest();
        Proto.Reader reader = new Proto.Reader(body);
        while (reader.hasMore()) {
            int field = reader.nextTag();
            if (field == 0) {
                break;
            }
            switch (field) {
                case 1:
                    request.sessionId = reader.readString();
                    break;
                case 2:
                    request.appPackage = reader.readString();
                    break;
                case 3:
                    request.width = (int) reader.readVarint();
                    break;
                case 4:
                    request.height = (int) reader.readVarint();
                    break;
                case 5:
                    request.dpi = (int) reader.readVarint();
                    break;
                case 6:
                    request.codec = (int) reader.readVarint();
                    break;
                case 7:
                    request.bitrateKbps = (int) reader.readVarint();
                    break;
                case 8:
                    request.maxFps = (int) reader.readVarint();
                    break;
                case 9:
                    request.launchApp = reader.readVarint() != 0;
                    break;
                default:
                    reader.skip();
                    break;
            }
        }
        return request.sessionId == null || request.sessionId.isEmpty() ? null : request;
    }

    private static KeyInput parseKey(byte[] body) {
        KeyInput key = new KeyInput();
        Proto.Reader reader = new Proto.Reader(body);
        while (reader.hasMore()) {
            int field = reader.nextTag();
            if (field == 0) {
                break;
            }
            switch (field) {
                case 1:
                    key.keycode = (int) reader.readVarint();
                    break;
                case 2:
                    key.down = reader.readVarint() == 1;
                    break;
                case 3:
                    key.metaState = (int) reader.readVarint();
                    break;
                default:
                    reader.skip();
                    break;
            }
        }
        return key.keycode > 0 ? key : null;
    }

    private static TextInput parseText(byte[] body) {
        TextInput text = new TextInput();
        Proto.Reader reader = new Proto.Reader(body);
        while (reader.hasMore()) {
            int field = reader.nextTag();
            if (field == 0) {
                break;
            }
            if (field == 1) {
                text.text = reader.readString();
            } else {
                reader.skip();
            }
        }
        return text;
    }

    private static boolean parseScreenPower(byte[] body) {
        boolean off = false;
        Proto.Reader reader = new Proto.Reader(body);
        while (reader.hasMore()) {
            int field = reader.nextTag();
            if (field == 0) {
                break;
            }
            if (field == 1) {
                off = reader.readVarint() != 0;
            } else {
                reader.skip();
            }
        }
        return off;
    }

    private static SetBitrate parseSetBitrate(byte[] body) {        SetBitrate bitrate = new SetBitrate();
        Proto.Reader reader = new Proto.Reader(body);
        while (reader.hasMore()) {
            int field = reader.nextTag();
            if (field == 0) {
                break;
            }
            switch (field) {
                case 2:
                    bitrate.bitrateKbps = (int) reader.readVarint();
                    break;
                case 3:
                    bitrate.maxFps = (int) reader.readVarint();
                    break;
                case 4:
                    bitrate.keyframeNow = reader.readVarint() != 0;
                    break;
                default:
                    reader.skip();
                    break;
            }
        }
        return bitrate;
    }

    private static ClipboardEvent parseClipboard(byte[] body) {
        ClipboardEvent event = new ClipboardEvent();
        Proto.Reader reader = new Proto.Reader(body);
        while (reader.hasMore()) {
            int field = reader.nextTag();
            if (field == 0) {
                break;
            }
            switch (field) {
                case 1:
                    event.kind = (int) reader.readVarint();
                    break;
                case 2:
                    event.text = reader.readString();
                    break;
                case 3:
                    event.mime = reader.readString();
                    break;
                case 4:
                    event.sensitive = reader.readVarint() != 0;
                    break;
                default:
                    reader.skip();
                    break;
            }
        }
        return event;
    }

    private static final class Hello {
        String token = "";
        String companionFingerprint = "";
        int protocolVersion = PROTOCOL_VERSION;
    }

    private static final class CreateRequest {
        String sessionId = "";
        String appPackage = "";
        int width;
        int height;
        int dpi;
        int codec;
        int bitrateKbps = 12_000;
        int maxFps = 60;
        boolean launchApp;
    }

    private static final class SetBitrate {
        int bitrateKbps = 12_000;
        int maxFps = 60;
        boolean keyframeNow;
    }

    private static final class KeyInput {
        int keycode;
        boolean down;
        int metaState;
    }

    private static final class TextInput {
        String text = "";
    }

    private static final class ClipboardEvent {
        int kind;
        String text;
        String mime;
        boolean sensitive;
    }
}
