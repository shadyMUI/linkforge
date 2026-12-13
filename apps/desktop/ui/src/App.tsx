import { useCallback, useEffect, useRef, useState } from "react";
import {
  cancelPairing,
  deleteFile,
  disconnect as disconnectDaemon,
  dismissNotification,
  downloadFile,
  listFiles,
  fetchPhotos,
  fetchThumbnail,
  getSnapshot,
  isDesktop,
  closeThread,
  openThread,
  pickFile,
  ping,
  renameFile,
  replyNotification,
  requestConversations,
  saveFile,
  savePhoto,
  sendSms,
  startMirror,
  startPairing,
  stopMirror,
  uploadFile,
} from "./bridge";
import type {
  ConversationView,
  MirrorView,
  NotificationView,
  PairingView,
  FileView,
  PhotoView,
  SessionView,
  SmsView,
  Snapshot,
} from "./types";

type Action =
  | "pair"
  | "cancel"
  | "disconnect"
  | "ping"
  | "mirror"
  | "unmirror"
  | "conversations"
  | "thread"
  | "sms"
  | "photos"
  | "photos-more"
  | "files"
  | "files-up"
  | "download"
  | "upload"
  | "rename"
  | "delete";

const POLL_MS = 1000;
const PAIRING_SECONDS = 120;

export default function App() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  // `offline` follows the poll; `error` keeps the last failed action until the
  // user closes it or an action succeeds.
  const [offline, setOffline] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<Action | null>(null);
  const [latency, setLatency] = useState<number | null>(null);
  const [filesMessage, setFilesMessage] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    if (!isDesktop()) {
      setOffline("This page must run inside the LinkForge desktop app.");
      return;
    }
    try {
      const next = await getSnapshot();
      setSnapshot(next);
      setOffline(null);
    } catch (failure) {
      setSnapshot(null);
      setOffline(messageOf(failure));
    }
  }, []);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => {
      void refresh();
    }, POLL_MS);
    return () => window.clearInterval(timer);
  }, [refresh]);

  async function run(action: Action, call: () => Promise<Snapshot>) {
    setBusy(action);
    try {
      setSnapshot(await call());
      setError(null);
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(null);
    }
  }

  async function measure() {
    setBusy("ping");
    try {
      setLatency(await ping());
      setError(null);
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(null);
    }
  }

  async function handleDismiss(key: string) {
    try {
      setSnapshot(await dismissNotification(key));
      setError(null);
    } catch (failure) {
      setError(messageOf(failure));
    }
  }

  async function handleReply(key: string, actionIndex: number, text: string) {
    try {
      setSnapshot(await replyNotification(key, actionIndex, text));
      setError(null);
    } catch (failure) {
      setError(messageOf(failure));
    }
  }

  async function handleOpenThread(threadId: number) {
    setBusy("thread");
    try {
      setSnapshot(await openThread(threadId));
      setError(null);
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(null);
    }
  }

  async function handleSendSms(
    threadId: number,
    recipients: string[],
    body: string,
  ) {
    setBusy("sms");
    try {
      setSnapshot(await sendSms(threadId, recipients, body));
      setError(null);
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(null);
    }
  }

  async function handleListFiles(path: string, action: Action) {
    setBusy(action);
    try {
      setSnapshot(await listFiles(path));
      setError(null);
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(null);
    }
  }

  async function handleDownload(path: string, name: string, choose: boolean) {
    setBusy("download");
    try {
      let saveTo = "";
      if (choose) {
        const picked = await saveFile(name);
        if (!picked) {
          return;
        }
        saveTo = picked;
      }
      const saved = await downloadFile(path, saveTo);
      setFilesMessage(choose ? `Saved to ${saved}` : `Copied to ${saved}`);
      setError(null);
    } catch (failure) {
      setFilesMessage(null);
      setError(messageOf(failure));
    } finally {
      setBusy(null);
    }
  }

  async function handleRename(path: string, newName: string) {
    setBusy("rename");
    try {
      const next = await renameFile(path, newName);
      setSnapshot(next);
      setFilesMessage(next.filesError ? null : `Renamed to ${newName}`);
      setError(null);
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(null);
    }
  }

  async function handleDelete(path: string) {
    setBusy("delete");
    try {
      const next = await deleteFile(path);
      setSnapshot(next);
      setFilesMessage(next.filesError ? null : "Deleted from the phone.");
      setError(null);
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(null);
    }
  }

  async function handleUpload() {
    const target = snapshot?.filesPath ?? "";
    if (!target) {
      return;
    }
    setBusy("upload");
    try {
      const picked = await pickFile();
      if (!picked) {
        return;
      }
      const saved = await uploadFile(picked, target);
      setFilesMessage(`Saved to ${saved}`);
      setSnapshot(await listFiles(target));
      setError(null);
    } catch (failure) {
      setFilesMessage(null);
      setError(messageOf(failure));
    } finally {
      setBusy(null);
    }
  }

  const session = snapshot?.session ?? null;
  const mirror = snapshot?.mirror ?? null;
  const pairing = snapshot?.pairing ?? null;
  const notifications = snapshot?.notifications ?? [];
  const history = snapshot?.history ?? [];
  const conversations = snapshot?.conversations ?? [];
  const threadId = snapshot?.threadId ?? null;
  const messages = snapshot?.messages ?? [];
  const smsError = snapshot?.smsError ?? null;
  const photos = snapshot?.photos ?? [];
  const photosNext = snapshot?.photosNext ?? null;
  const files = snapshot?.files ?? [];
  const filesPath = snapshot?.filesPath ?? "";
  const filesWritable = snapshot?.filesWritable ?? false;
  const filesError = snapshot?.filesError ?? null;
  const photosRequested = useRef(false);
  const filesRequested = useRef(false);

  useEffect(() => {
    if (session && !photosRequested.current) {
      photosRequested.current = true;
      void run("photos", () => fetchPhotos(""));
    }
    if (!session) {
      photosRequested.current = false;
    }
  }, [session]);

  useEffect(() => {
    if (session && !filesRequested.current) {
      filesRequested.current = true;
      void handleListFiles("", "files");
    }
    if (!session) {
      filesRequested.current = false;
    }
  }, [session]);

  return (
    <div className="app">
      <aside className="rail">
        <div className="brand">
          <span className="brand-mark">LF</span>
          <div>
            <h1>LinkForge</h1>
            <p>Local link</p>
          </div>
        </div>

        <div className="device-card">
          <span className="eyebrow">This desktop</span>
          <strong>{snapshot?.device.name ?? "Daemon offline"}</strong>
          <span className="mono subtle">
            {snapshot ? `ID ${snapshot.device.id}` : "IPC idle"}
          </span>
          <div className="device-meta">
            <span>{snapshot?.device.lanAddress ?? "no LAN address"}</span>
            <span>UDP {snapshot?.device.port ?? "—"}</span>
          </div>
        </div>

        <nav className="rail-nav" aria-label="Sections">
          <span className="nav-item active">Overview</span>
          <span className="nav-item">
            Notifications <em>{notifications.length}</em>
          </span>
          <span className={threadId !== null ? "nav-item active" : "nav-item"}>
            Messages <em>{conversations.length}</em>
          </span>
          <span className={photos.length > 0 ? "nav-item active" : "nav-item"}>
            Photos <em>{photos.length}</em>
          </span>
          <span className={filesPath ? "nav-item active" : "nav-item"}>
            Files <em>{files.length}</em>
          </span>
        </nav>

        <div className="rail-foot">
          <span>
            {snapshot
              ? `${snapshot.pins} paired ${snapshot.pins === 1 ? "phone" : "phones"}`
              : "— paired"}
          </span>
          <span>v{snapshot?.device.version ?? "0.1.0"}</span>
        </div>
      </aside>

      <main className="main">
        <header className="topbar">
          <div>
            <span className="eyebrow">Base Mode</span>
            <h2>Your phone, on your desk.</h2>
          </div>
          <div className={session ? "status-chip live" : "status-chip"}>
            <span className="status-dot" />
            {session ? "Connected" : offline ? "Offline" : "Waiting"}
          </div>
        </header>

        {offline && (
          <div className="banner" role="alert">
            <div>
              <strong>Daemon not reachable.</strong>
              <span>{offline}</span>
            </div>
            <code>linkforge-daemon run</code>
          </div>
        )}

        {error && !offline && (
          <div className="banner" role="alert">
            <div>
              <strong>That did not work.</strong>
              <span>{error}</span>
            </div>
            <button className="ghost small" onClick={() => setError(null)}>
              Close
            </button>
          </div>
        )}

        {session ? (
          <SessionPanel
            session={session}
            mirror={mirror}
            busy={busy}
            latency={latency}
            onPing={() => void measure()}
            onMirror={() => void run("mirror", startMirror)}
            onStopMirror={() => void run("unmirror", stopMirror)}
            onDisconnect={() => void run("disconnect", disconnectDaemon)}
          />
        ) : pairing ? (
          <PairingPanel
            pairing={pairing}
            busy={busy}
            onCancel={() => void run("cancel", cancelPairing)}
          />
        ) : (
          <IdlePanel
            available={snapshot !== null}
            busy={busy === "pair"}
            onPair={() => void run("pair", startPairing)}
          />
        )}

        <MessagesPanel
          conversations={conversations}
          threadId={threadId}
          messages={messages}
          smsError={smsError}
          connected={session !== null}
          busy={busy}
          onRefresh={() => void run("conversations", requestConversations)}
          onOpen={(id) => void handleOpenThread(id)}
          onClose={() => void run("thread", closeThread)}
          onSend={(id, recipients, body) =>
            void handleSendSms(id, recipients, body)
          }
        />

        <PhotosPanel
          photos={photos}
          hasMore={photosNext !== null}
          connected={session !== null}
          busy={busy}
          onRefresh={() => void run("photos", () => fetchPhotos(""))}
          onLoadMore={() =>
            void run("photos-more", () => fetchPhotos(photosNext ?? ""))
          }
        />

        <FilesPanel
          files={files}
          path={filesPath}
          writable={filesWritable}
          errorText={filesError}
          message={filesMessage}
          connected={session !== null}
          busy={busy}
          onOpen={(path) => void handleListFiles(path, "files")}
          onUp={() =>
            void handleListFiles(
              filesPath.replace(/\/[^/]+$/, ""),
              "files-up",
            )
          }
          onRefresh={() => void handleListFiles(filesPath, "files")}
          onDownload={(path, name, choose) =>
            void handleDownload(path, name, choose)
          }
          onRename={(path, newName) => void handleRename(path, newName)}
          onDelete={(path) => void handleDelete(path)}
          onUpload={() => void handleUpload()}
        />

        <NotificationsPanel
          notifications={notifications}
          history={history}
          connected={session !== null}
          onDismiss={(key) => void handleDismiss(key)}
          onReply={(key, actionIndex, text) =>
            void handleReply(key, actionIndex, text)
          }
        />

        <footer className="footer">
          <span className="mono subtle">
            {snapshot
              ? `Key ${snapshot.device.fingerprint.slice(0, 16)}…`
              : "No key loaded"}
          </span>
          <span>No account · no cloud · LAN only</span>
        </footer>
      </main>
    </div>
  );
}

function IdlePanel({
  available,
  busy,
  onPair,
}: {
  available: boolean;
  busy: boolean;
  onPair: () => void;
}) {
  return (
    <section className="panel idle-panel">
      <div className="idle-copy">
        <span className="eyebrow">Pairing</span>
        <h3>Connect a phone</h3>
        <p>
          Scan one QR code with LinkForge on Android. The keys stay on this
          desktop and on the phone. No server sees them.
        </p>
        <div className="actions">
          <button
            className="primary"
            onClick={onPair}
            disabled={!available || busy}
          >
            {busy ? "Opening…" : "Pair a phone"}
          </button>
          <span className="hint">The code stays valid for 120 seconds.</span>
        </div>
      </div>
      <div className="facts">
        <Fact title="Local only" body="QUIC on your LAN, never through a relay." />
        <Fact title="Pinned keys" body="A phone is trusted only after one QR scan." />
        <Fact title="Base Mode" body="No USB cable and no extra privileges needed." />
      </div>
    </section>
  );
}

function PairingPanel({
  pairing,
  busy,
  onCancel,
}: {
  pairing: PairingView;
  busy: Action | null;
  onCancel: () => void;
}) {
  const remaining = Math.max(0, Math.min(PAIRING_SECONDS, pairing.expiresInSecs));
  const progress = (remaining / PAIRING_SECONDS) * 100;

  return (
    <section className="panel pair-panel">
      <div className="pair-copy">
        <span className="eyebrow">Pairing window</span>
        <h3>Scan with LinkForge on Android</h3>
        <p>
          Open the app, choose <em>Pair a desktop</em>, then <em>Scan QR code</em>.
          The secret is used once and deleted after the handshake.
        </p>
        <div className="countdown">
          <div className="countdown-track">
            <div className="countdown-fill" style={{ width: `${progress}%` }} />
          </div>
          <span className="mono subtle">{remaining}s left</span>
        </div>
        <button
          className="ghost"
          onClick={onCancel}
          disabled={busy === "cancel"}
        >
          {busy === "cancel" ? "Closing…" : "Cancel pairing"}
        </button>
      </div>
      <div className="qr-tile" aria-label="Pairing QR code">
        <div
          className="qr"
          style={{ gridTemplateColumns: `repeat(${pairing.qr.size}, 1fr)` }}
        >
          {pairing.qr.cells.map((dark, index) => (
            <span key={index} className={dark ? "qr-dark" : "qr-light"} />
          ))}
        </div>
      </div>
    </section>
  );
}

function SessionPanel({
  session,
  mirror,
  busy,
  latency,
  onPing,
  onMirror,
  onStopMirror,
  onDisconnect,
}: {
  session: SessionView;
  mirror: MirrorView | null;
  busy: Action | null;
  latency: number | null;
  onPing: () => void;
  onMirror: () => void;
  onStopMirror: () => void;
  onDisconnect: () => void;
}) {
  return (
    <section className="panel session-panel">
      <div className="session-head">
        <span className="live-dot" />
        <div>
          <span className="eyebrow">Connected phone</span>
          <h3>{session.peerName}</h3>
        </div>
        <span className="pill">{session.tier === "pro" ? "Pro Mode" : "Base Mode"}</span>
      </div>

      <div className="stat-grid">
        <Stat
          label="Round trip"
          value={`${session.rttMs} ms`}
          note={`Connected ${duration(session.connectedSecs)}`}
        />
        <Stat label="Link" value="QUIC / mTLS" note="TLS 1.3 · pinned" />
        <Stat
          label="Phone key"
          value={shortFingerprint(session.peerFingerprint)}
          note={`Device ${session.peerId}`}
          mono
        />
        <Stat
          label="Session"
          value={session.sessionId.slice(0, 8)}
          note="uuid v7"
          mono
        />
      </div>

      <div className="actions">
        {mirror ? (
          <button
            className="ghost"
            onClick={onStopMirror}
            disabled={busy === "unmirror"}
          >
            {busy === "unmirror" ? "Closing…" : "Close phone screen"}
          </button>
        ) : (
          <button
            className="primary"
            onClick={onMirror}
            disabled={busy === "mirror"}
          >
            {busy === "mirror" ? "Waiting for the phone…" : "Open phone screen"}
          </button>
        )}
        <button className="ghost" onClick={onPing} disabled={busy === "ping"}>
          {busy === "ping" ? "Measuring…" : "Test latency"}
        </button>
        {latency !== null && <span className="ok">Last ping {latency} ms</span>}
        <button
          className="danger"
          onClick={onDisconnect}
          disabled={busy === "disconnect"}
        >
          {busy === "disconnect" ? "Closing…" : "Disconnect"}
        </button>
      </div>
      {mirror && (
        <p className="hint">
          The phone screen is in its own window. Accept the prompt on the phone
          if it appears.
        </p>
      )}
    </section>
  );
}

function MessagesPanel({
  conversations,
  threadId,
  messages,
  smsError,
  connected,
  busy,
  onRefresh,
  onOpen,
  onClose,
  onSend,
}: {
  conversations: ConversationView[];
  threadId: number | null;
  messages: SmsView[];
  smsError: string | null;
  connected: boolean;
  busy: Action | null;
  onRefresh: () => void;
  onOpen: (threadId: number) => void;
  onClose: () => void;
  onSend: (threadId: number, recipients: string[], body: string) => void;
}) {
  const [text, setText] = useState("");
  const open = threadId === null ? null : conversations.find((item) => item.threadId === threadId) ?? null;
  const openTitle = open
    ? open.displayName || open.address
    : messages[0]
      ? messages[0].address
      : "Conversation";
  const recipients = open ? [open.address] : messages[0] ? [messages[0].address] : [];

  useEffect(() => {
    setText("");
  }, [threadId]);

  return (
    <section className="panel messages-panel">
      <div className="section-head">
        <div>
          <span className="eyebrow">SMS on the phone</span>
          <h3>Messages</h3>
        </div>
        <div className="actions messages-head-actions">
          {threadId === null && (
            <button
              className="ghost small"
              onClick={onRefresh}
              disabled={!connected || busy === "conversations"}
            >
              {busy === "conversations" ? "Loading…" : "Refresh"}
            </button>
          )}
          <span className="pill">{conversations.length} threads</span>
        </div>
      </div>

      {threadId === null ? (
        conversations.length === 0 ? (
          <p className="empty">
            {connected
              ? "No texts yet. Check SMS access on the phone and send a text to it."
              : "Connect a phone to read and send its texts here."}
          </p>
        ) : (
          <ul className="sms-list">
            {conversations.map((item) => (
              <li key={item.threadId}>
                <button
                  className="sms-row"
                  onClick={() => onOpen(item.threadId)}
                  disabled={busy === "thread"}
                >
                  <span className="sms-row-main">
                    <span className="sms-who">
                      {item.displayName || item.address}
                    </span>
                    <span className="sms-snippet">{item.snippet}</span>
                  </span>
                  <span className="sms-row-side">
                    <span>{ago(item.lastMessageUnixMs)}</span>
                    {item.unreadCount > 0 && (
                      <em className="sms-badge">{item.unreadCount}</em>
                    )}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )
      ) : (
        <div className="sms-thread">
          <div className="sms-thread-head">
            <button
              className="ghost small"
              onClick={onClose}
              disabled={busy === "thread"}
            >
              ← All conversations
            </button>
            <span className="sms-who">{openTitle}</span>
          </div>
          <ul className="bubble-list">
            {messages.length === 0 ? (
              <li className="empty">No messages in this conversation yet.</li>
            ) : (
              messages.map((item) => (
                <li
                  key={item.messageId}
                  className={item.incoming ? "bubble in" : "bubble out"}
                >
                  <span>{item.body}</span>
                  <span className="bubble-time">
                    {ago(item.timestampUnixMs)}
                  </span>
                </li>
              ))
            )}
          </ul>
          {smsError && <p className="sms-error">{smsError}</p>}
          <form
            className="sms-compose"
            onSubmit={(event) => {
              event.preventDefault();
              const body = text.trim();
              if (!body || recipients.length === 0) return;
              onSend(threadId, recipients, body);
              setText("");
            }}
          >
            <input
              value={text}
              onChange={(event) => setText(event.target.value)}
              placeholder="Write a text message"
            />
            <button className="primary small" type="submit" disabled={busy === "sms"}>
              {busy === "sms" ? "Sending…" : "Send"}
            </button>
          </form>
        </div>
      )}
    </section>
  );
}

function PhotosPanel({
  photos,
  hasMore,
  connected,
  busy,
  onRefresh,
  onLoadMore,
}: {
  photos: PhotoView[];
  hasMore: boolean;
  connected: boolean;
  busy: Action | null;
  onRefresh: () => void;
  onLoadMore: () => void;
}) {
  const [thumbs, setThumbs] = useState<Record<number, string>>({});
  const started = useRef<Set<number>>(new Set());
  const [viewing, setViewing] = useState<PhotoView | null>(null);
  const [preview, setPreview] = useState<string | null>(null);
  const [viewerError, setViewerError] = useState<string | null>(null);
  const [viewerNote, setViewerNote] = useState<string | null>(null);
  const [viewerBusy, setViewerBusy] = useState<
    "preview" | "save" | "copy" | null
  >(null);
  const previewUrl = useRef<string | null>(null);
  const openToken = useRef(0);

  useEffect(() => {
    if (!connected) {
      return;
    }
    let cancelled = false;
    const queue = photos.filter((photo) => !started.current.has(photo.mediaId));

    async function load(photo: PhotoView) {
      started.current.add(photo.mediaId);
      try {
        const bytes = await fetchThumbnail(photo.mediaId);
        if (cancelled) return;
        const url = URL.createObjectURL(
          new Blob([new Uint8Array(bytes)], { type: "image/webp" }),
        );
        setThumbs((prev) => ({ ...prev, [photo.mediaId]: url }));
      } catch {
        // Leave the placeholder; the next refresh tries again.
        started.current.delete(photo.mediaId);
      }
    }

    async function drain() {
      for (let index = 0; index < queue.length; index += 4) {
        await Promise.all(queue.slice(index, index + 4).map(load));
        if (cancelled) return;
      }
    }

    void drain();
    return () => {
      cancelled = true;
    };
  }, [photos, connected]);

  useEffect(() => {
    return () => {
      if (previewUrl.current) {
        URL.revokeObjectURL(previewUrl.current);
      }
    };
  }, []);

  function closeViewer() {
    openToken.current += 1;
    setViewing(null);
    setPreview(null);
    setViewerError(null);
    setViewerNote(null);
    setViewerBusy(null);
    if (previewUrl.current) {
      URL.revokeObjectURL(previewUrl.current);
      previewUrl.current = null;
    }
  }

  async function openViewer(photo: PhotoView) {
    const token = openToken.current + 1;
    openToken.current = token;
    setViewing(photo);
    setPreview(null);
    setViewerError(null);
    setViewerNote(null);
    setViewerBusy("preview");
    if (previewUrl.current) {
      URL.revokeObjectURL(previewUrl.current);
      previewUrl.current = null;
    }
    try {
      const data = await fetchThumbnail(photo.mediaId, 1600);
      if (openToken.current !== token) return;
      const url = URL.createObjectURL(
        new Blob([new Uint8Array(data)], { type: photo.mime || "image/jpeg" }),
      );
      previewUrl.current = url;
      setPreview(url);
    } catch (failure) {
      if (openToken.current === token) {
        setViewerError(messageOf(failure));
      }
    } finally {
      if (openToken.current === token) {
        setViewerBusy(null);
      }
    }
  }

  async function saveViewing(choose: boolean) {
    if (!viewing) return;
    setViewerBusy(choose ? "save" : "copy");
    setViewerError(null);
    setViewerNote(null);
    try {
      const name = viewing.displayName || "photo.jpg";
      let saveTo = "";
      if (choose) {
        const picked = await saveFile(name);
        if (!picked) return;
        saveTo = picked;
      }
      const saved = await savePhoto(viewing.mediaId, name, saveTo);
      setViewerNote(choose ? `Saved to ${saved}` : `Copied to ${saved}`);
    } catch (failure) {
      setViewerError(messageOf(failure));
    } finally {
      setViewerBusy(null);
    }
  }

  return (
    <section className="panel photos-panel">
      <div className="section-head">
        <div>
          <span className="eyebrow">Gallery on the phone</span>
          <h3>Photos</h3>
        </div>
        <div className="actions messages-head-actions">
          <button
            className="ghost small"
            onClick={onRefresh}
            disabled={!connected || busy === "photos"}
          >
            {busy === "photos" ? "Loading…" : "Refresh"}
          </button>
          {hasMore && (
            <button
              className="ghost small"
              onClick={onLoadMore}
              disabled={busy === "photos-more"}
            >
              {busy === "photos-more" ? "Loading…" : "Load more"}
            </button>
          )}
          <span className="pill">{photos.length} photos</span>
        </div>
      </div>
      {photos.length === 0 ? (
        <p className="empty">
          {connected
            ? "No photos yet. Allow photo access on the phone to show its gallery here."
            : "Connect a phone to see its photos here."}
        </p>
      ) : (
        <ul className="photo-grid">
          {photos.map((photo) => (
            <li key={photo.mediaId} className="photo">
              <button
                type="button"
                className="photo-open"
                onClick={() => void openViewer(photo)}
                title={photo.displayName}
                aria-label={`Open ${photo.displayName || "photo"}`}
              >
                {thumbs[photo.mediaId] ? (
                  <img
                    src={thumbs[photo.mediaId]}
                    alt={photo.displayName}
                    loading="lazy"
                  />
                ) : (
                  <span className="photo-empty" />
                )}
              </button>
            </li>
          ))}
        </ul>
      )}
      {viewing && (
        <div
          className="modal-backdrop photo-viewer"
          role="presentation"
          onClick={closeViewer}
        >
          <div
            className="photo-viewer-card"
            role="dialog"
            aria-modal="true"
            aria-label={viewing.displayName || "Photo"}
            onClick={(event) => event.stopPropagation()}
          >
            <header className="photo-viewer-head">
              <div>
                <strong>{viewing.displayName || "Photo"}</strong>
                <span className="subtle">
                  {viewing.width}×{viewing.height} · {bytes(viewing.sizeBytes)}{" "}
                  · {date(viewing.dateTakenUnixMs)}
                </span>
              </div>
              <button className="ghost small" onClick={closeViewer}>
                Close
              </button>
            </header>
            <div className="photo-viewer-stage">
              {preview ? (
                <img src={preview} alt={viewing.displayName || "Photo"} />
              ) : (
                <span className="empty">
                  {viewerBusy === "preview"
                    ? "Loading the photo…"
                    : "No preview."}
                </span>
              )}
            </div>
            {viewerError && <p className="sms-error">{viewerError}</p>}
            {viewerNote && <p className="files-message">{viewerNote}</p>}
            <footer className="modal-actions">
              <button
                className="primary small"
                onClick={() => void saveViewing(true)}
                disabled={viewerBusy !== null}
              >
                {viewerBusy === "save" ? "Saving…" : "Save to PC…"}
              </button>
              <button
                className="ghost small"
                onClick={() => void saveViewing(false)}
                disabled={viewerBusy !== null}
              >
                {viewerBusy === "copy" ? "Copying…" : "Copy to PC"}
              </button>
            </footer>
          </div>
        </div>
      )}
    </section>
  );
}

function FilesPanel({
  files,
  path,
  writable,
  errorText,
  message,
  connected,
  busy,
  onOpen,
  onUp,
  onRefresh,
  onDownload,
  onRename,
  onDelete,
  onUpload,
}: {
  files: FileView[];
  path: string;
  writable: boolean;
  errorText: string | null;
  message: string | null;
  connected: boolean;
  busy: Action | null;
  onOpen: (path: string) => void;
  onUp: () => void;
  onRefresh: () => void;
  onDownload: (path: string, name: string, choose: boolean) => void;
  onRename: (path: string, newName: string) => void;
  onDelete: (path: string) => void;
  onUpload: () => void;
}) {
  const atRoot = path === "" || path.split("/").filter(Boolean).length <= 3;
  const [menu, setMenu] = useState<FileView | null>(null);
  const [renaming, setRenaming] = useState<FileView | null>(null);
  const [newName, setNewName] = useState("");
  const [deleting, setDeleting] = useState<FileView | null>(null);

  useEffect(() => {
    setMenu(null);
    setRenaming(null);
    setDeleting(null);
  }, [path]);
  return (
    <section className="panel files-panel">
      <div className="section-head">
        <div>
          <span className="eyebrow">Storage on the phone</span>
          <h3>Files</h3>
        </div>
        <div className="actions messages-head-actions">
          <button
            className="ghost small"
            onClick={onUp}
            disabled={!connected || atRoot || busy === "files-up"}
          >
            Up
          </button>
          <button
            className="ghost small"
            onClick={onRefresh}
            disabled={!connected || busy === "files"}
          >
            {busy === "files" ? "Loading…" : "Refresh"}
          </button>
          <button
            className="ghost small"
            onClick={onUpload}
            disabled={!connected || !writable || busy === "upload"}
          >
            {busy === "upload" ? "Copying…" : "Upload here"}
          </button>
          <span className="pill">{files.length} items</span>
        </div>
      </div>
      <p className="files-path mono">{path || "Phone storage"}</p>
      {errorText && <p className="sms-error">{errorText}</p>}
      {message && <p className="files-message">{message}</p>}
      {!connected ? (
        <p className="empty">Connect a phone to browse its files here.</p>
      ) : files.length === 0 ? (
        <p className="empty">
          This folder is empty. Allow all files access on the phone to open
          other folders.
        </p>
      ) : (
        <ul className="file-list">
          {files.map((file) => (
            <li key={file.path} className="file-row">
              <button
                className={file.isDir ? "file-name folder" : "file-name"}
                onClick={file.isDir ? () => onOpen(file.path) : undefined}
                disabled={!file.isDir}
                title={file.name}
              >
                <span className="file-icon">{file.isDir ? "▸" : "·"}</span>
                <span className="file-label">{file.name}</span>
                <span className="file-date subtle">
                  {date(file.mtimeUnixMs)}
                </span>
                <span className="subtle">
                  {file.isDir ? "folder" : bytes(file.sizeBytes)}
                </span>
              </button>
              <button
                className="icon-button"
                aria-label={`Actions for ${file.name}`}
                aria-haspopup="menu"
                onClick={() => setMenu(menu?.path === file.path ? null : file)}
              >
                ⋯
              </button>
              {menu?.path === file.path && (
                <div className="file-menu" role="menu">
                  <button
                    role="menuitem"
                    onClick={() => {
                      setMenu(null);
                      setNewName(file.name);
                      setRenaming(file);
                    }}
                  >
                    Rename
                  </button>
                  {!file.isDir && (
                    <>
                      <button
                        role="menuitem"
                        onClick={() => {
                          setMenu(null);
                          onDownload(file.path, file.name, true);
                        }}
                      >
                        Download to PC…
                      </button>
                      <button
                        role="menuitem"
                        onClick={() => {
                          setMenu(null);
                          onDownload(file.path, file.name, false);
                        }}
                      >
                        Copy to PC
                      </button>
                    </>
                  )}
                  <button
                    role="menuitem"
                    className="danger-item"
                    onClick={() => {
                      setMenu(null);
                      setDeleting(file);
                    }}
                  >
                    Delete
                  </button>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
      {menu && (
        <div className="menu-backdrop" onClick={() => setMenu(null)} />
      )}
      {renaming && (
        <div className="modal-backdrop">
          <form
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-label={`Rename ${renaming.name}`}
            onSubmit={(event) => {
              event.preventDefault();
              const name = newName.trim();
              if (!name || name === renaming.name) {
                setRenaming(null);
                return;
              }
              onRename(renaming.path, name);
              setRenaming(null);
            }}
          >
            <span className="eyebrow">Rename on the phone</span>
            <strong>{renaming.name}</strong>
            <input
              autoFocus
              value={newName}
              onChange={(event) => setNewName(event.target.value)}
              aria-label="New name"
            />
            <div className="modal-actions">
              <button
                type="button"
                className="ghost small"
                onClick={() => setRenaming(null)}
              >
                Cancel
              </button>
              <button
                type="submit"
                className="primary small"
                disabled={
                  busy === "rename" ||
                  !newName.trim() ||
                  newName.trim() === renaming.name
                }
              >
                {busy === "rename" ? "Renaming…" : "Rename"}
              </button>
            </div>
          </form>
        </div>
      )}
      {deleting && (
        <div className="modal-backdrop">
          <div
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-label={`Delete ${deleting.name}`}
          >
            <span className="eyebrow">Delete on the phone</span>
            <strong>{deleting.name}</strong>
            <p className="hint">
              {deleting.isDir
                ? "The folder and everything inside it are removed. This cannot be undone."
                : "The file is removed. This cannot be undone."}
            </p>
            <div className="modal-actions">
              <button
                type="button"
                className="ghost small"
                onClick={() => setDeleting(null)}
              >
                Cancel
              </button>
              <button
                type="button"
                className="danger small"
                disabled={busy === "delete"}
                onClick={() => {
                  onDelete(deleting.path);
                  setDeleting(null);
                }}
              >
                {busy === "delete" ? "Deleting…" : "Delete"}
              </button>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}

function date(unixMs: number): string {
  if (!unixMs) return "";
  return new Date(unixMs).toLocaleDateString(undefined, {
    day: "2-digit",
    month: "short",
    year: "numeric",
  });
}

function bytes(value: number): string {
  if (value < 1024) return `${value} B`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(0)} KB`;
  if (value < 1024 * 1024 * 1024) return `${(value / 1024 / 1024).toFixed(1)} MB`;
  return `${(value / 1024 / 1024 / 1024).toFixed(1)} GB`;
}

function NotificationsPanel({
  notifications,
  history,
  connected,
  onDismiss,
  onReply,
}: {
  notifications: NotificationView[];
  history: NotificationView[];
  connected: boolean;
  onDismiss: (key: string) => void;
  onReply: (key: string, actionIndex: number, text: string) => void;
}) {
  const [replying, setReplying] = useState<string | null>(null);
  const [replyText, setReplyText] = useState("");

  return (
    <section className="panel notifications-panel">
      <div className="section-head">
        <div>
          <span className="eyebrow">From the phone</span>
          <h3>Notifications</h3>
        </div>
        <span className="pill">{notifications.length} live</span>
      </div>
      {notifications.length === 0 ? (
        <p className="empty">
          {history.length > 0
            ? "No live notifications. The phone cleared them."
            : connected
              ? "No notifications yet. Turn on notification access on the phone to send them here."
              : "Connect a phone to see its notifications here."}
        </p>
      ) : (
        <ul className="notif-list">
          {notifications.map((item) => (
            <li key={item.key} className="notif">
              <div className="notif-head">
                <span className="notif-app">{item.app}</span>
                <span>{ago(item.postedAtUnixMs)}</span>
              </div>
              {item.title && <strong className="notif-title">{item.title}</strong>}
              {item.text && <span className="notif-text">{item.text}</span>}
              <div className="notif-actions">
                {item.replyActionIndex >= 0 && (
                  <button
                    className="ghost small"
                    onClick={() => {
                      setReplying(replying === item.key ? null : item.key);
                      setReplyText("");
                    }}
                  >
                    {replying === item.key ? "Cancel" : "Reply"}
                  </button>
                )}
                {!item.ongoing && (
                  <button
                    className="ghost small"
                    onClick={() => onDismiss(item.key)}
                  >
                    Dismiss
                  </button>
                )}
              </div>
              {replying === item.key && (
                <form
                  className="reply-form"
                  onSubmit={(event) => {
                    event.preventDefault();
                    const text = replyText.trim();
                    if (!text) return;
                    onReply(item.key, item.replyActionIndex, text);
                    setReplyText("");
                    setReplying(null);
                  }}
                >
                  <input
                    autoFocus
                    value={replyText}
                    onChange={(event) => setReplyText(event.target.value)}
                    placeholder="Write a reply"
                  />
                  <button className="primary small" type="submit">
                    Send
                  </button>
                </form>
              )}
            </li>
          ))}
        </ul>
      )}
      {history.length > 0 && (
        <div className="notif-history">
          <div className="history-head">
            <span className="eyebrow">Earlier</span>
            <span>{history.length} removed</span>
          </div>
          <ul className="notif-list history">
            {history.map((item) => (
              <li key={item.key} className="notif gone">
                <div className="notif-head">
                  <span className="notif-app">{item.app}</span>
                  <span>{ago(item.postedAtUnixMs)}</span>
                </div>
                {item.title && (
                  <strong className="notif-title">{item.title}</strong>
                )}
                {item.text && <span className="notif-text">{item.text}</span>}
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}

function ago(postedAtUnixMs: number): string {
  const seconds = Math.max(0, Math.round((Date.now() - postedAtUnixMs) / 1000));
  if (seconds < 60) return "now";
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  return `${Math.floor(hours / 24)} d ago`;
}

function Fact({ title, body }: { title: string; body: string }) {
  return (
    <div className="fact">
      <strong>{title}</strong>
      <span>{body}</span>
    </div>
  );
}

function Stat({
  label,
  value,
  note,
  mono = false,
}: {
  label: string;
  value: string;
  note: string;
  mono?: boolean;
}) {
  return (
    <div className="stat">
      <span className="eyebrow">{label}</span>
      <strong className={mono ? "mono" : undefined}>{value}</strong>
      <span className="subtle">{note}</span>
    </div>
  );
}

function messageOf(failure: unknown): string {
  if (failure instanceof Error) return failure.message;
  return String(failure);
}

function duration(totalSeconds: number): string {
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return `${minutes}:${String(seconds).padStart(2, "0")}`;
}

function shortFingerprint(fingerprint: string): string {
  return fingerprint.length > 16 ? `${fingerprint.slice(0, 16)}…` : fingerprint;
}
