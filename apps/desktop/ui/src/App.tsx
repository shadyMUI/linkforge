// Window shell: connection state, phone pane, section tabs, messages to the
// user. Each section lives in its own file and loads its data when opened.

import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  callAction,
  cancelPairing,
  getSnapshot,
  isDesktop,
  startMirror,
  startPairing,
  stopMirror,
  uploadFile,
} from "./bridge";
import { AppsSection } from "./AppsSection";
import { CallsSection } from "./CallsSection";
import { FilesSection } from "./FilesSection";
import { errorText, t } from "./i18n";
import { MessagesSection } from "./MessagesSection";
import { clock, Icon, type IconName } from "./parts";
import { PhonePane } from "./PhonePane";
import { PhotosSection } from "./PhotosSection";
import { ProSection } from "./ProSection";
import { SettingsSection } from "./SettingsSection";
import { TransfersPanel } from "./TransfersPanel";
import { UpdateBar, useUpdateStatus } from "./Updates";
import type { CallView, PairingView, Snapshot } from "./types";

const POLL_MS = 1000;
const PAIRING_SECONDS = 120;
const TOAST_MS = 7000;

export type Toast = { text: string; undo?: () => void };

/**
 * Run one command that answers with a new snapshot. Resolves to true when it
 * worked; a failure shows in the error bar.
 */
export type Run = (
  name: string,
  call: () => Promise<Snapshot>,
  done?: Toast,
) => Promise<boolean>;

export type SectionProps = {
  snapshot: Snapshot;
  busy: string | null;
  run: Run;
  /** Show a failure, or clear the bar with null. */
  fail: (failure: unknown) => void;
  toast: (toast: Toast) => void;
  /** Open the in-app Pro Mode guide. */
  onOpenPro: () => void;
};

const SECTIONS = [
  ["messages", "messages"],
  ["calls", "calls"],
  ["apps", "apps"],
  ["photos", "photos"],
  ["files", "files"],
  ["pro", "window"],
  ["settings", "settings"],
] as const satisfies readonly (readonly [string, IconName])[];

type SectionName = (typeof SECTIONS)[number][0];

export default function App() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [offline, setOffline] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [toast, setToast] = useState<Toast | null>(null);
  const [section, setSection] = useState<SectionName>(
    // Picking a language loads the window again: stay in Settings then.
    () =>
      window.location.hash === "#settings"
        ? "settings"
        : window.location.hash === "#pro"
          ? "pro"
          : "messages",
  );
  const [compose, setCompose] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const [update, setUpdate] = useUpdateStatus();

  const refresh = useCallback(async () => {
    try {
      setSnapshot(await getSnapshot());
      setOffline(null);
    } catch (failure) {
      setSnapshot(null);
      setOffline(errorText(failure));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const transfersActive = Boolean(
    snapshot?.transfers.some(
      (item) => item.state === "queued" || item.state === "running",
    ),
  );

  // Poll faster while files move, so the progress bars stay smooth.
  useEffect(() => {
    const timer = window.setInterval(
      () => void refresh(),
      transfersActive ? 250 : POLL_MS,
    );
    return () => window.clearInterval(timer);
  }, [refresh, transfersActive]);

  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(null), TOAST_MS);
    return () => window.clearTimeout(timer);
  }, [toast]);

  const run: Run = useCallback(async (name, call, done) => {
    setBusy(name);
    try {
      setSnapshot(await call());
      setError(null);
      if (done) setToast(done);
      return true;
    } catch (failure) {
      setError(errorText(failure));
      return false;
    } finally {
      setBusy((current) => (current === name ? null : current));
    }
  }, []);

  const fail = useCallback((failure: unknown) => {
    setError(failure === null ? null : errorText(failure));
  }, []);

  const connected = Boolean(snapshot?.session);
  const mirrored = Boolean(snapshot?.mirror);
  const filesPath = snapshot?.filesPath ?? "";
  const keys = useRef({ connected, mirrored, busy, section, filesPath, run });
  keys.current = { connected, mirrored, busy, section, filesPath, run };

  useEffect(() => {
    if (!connected) setDragging(false);
  }, [connected]);

  useEffect(() => {
    if (!isDesktop()) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === "enter") {
          if (keys.current.connected) setDragging(true);
          return;
        }
        if (payload.type === "leave") {
          setDragging(false);
          return;
        }
        if (payload.type !== "drop") return;
        setDragging(false);
        const state = keys.current;
        if (!state.connected || payload.paths.length === 0) return;
        const target =
          state.section === "files" && state.filesPath
            ? state.filesPath
            : "/storage/emulated/0/Download";
        void (async () => {
          let sent = 0;
          for (const path of payload.paths) {
            if (await state.run("transfer", () => uploadFile(path, target))) {
              sent += 1;
            }
          }
          if (sent > 0) setToast({ text: t.filesAdded(sent) });
        })();
      })
      .then((dispose) => {
        if (disposed) dispose();
        else unlisten = dispose;
      })
      .catch(() => {
        // A browser preview has no drag-and-drop bridge.
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (!event.ctrlKey || event.altKey || event.shiftKey) return;
      const index = Number(event.key) - 1;
      const target = SECTIONS[index];
      if (target) {
        event.preventDefault();
        setSection(target[0]);
      } else if (event.key.toLowerCase() === "p") {
        event.preventDefault();
        const state = keys.current;
        if (state.connected && state.busy !== "screen") {
          void run("screen", state.mirrored ? stopMirror : startMirror);
        }
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [run]);

  const props = snapshot && {
    snapshot,
    busy,
    run,
    fail,
    toast: setToast,
    onOpenPro: () => setSection("pro"),
  };
  const showSettings = section === "settings";
  const showPro = section === "pro";

  return (
    <div className={connected ? "app" : "app solo"}>
      <a className="skip" href="#content">
        {t.skipToContent}
      </a>
      {snapshot && connected && (
        <PhonePane
          snapshot={snapshot}
          busy={busy}
          run={run}
          onOpenPro={() => setSection("pro")}
        />
      )}
      <main id="content" tabIndex={-1}>
        {(connected || (snapshot && (showSettings || showPro))) && (
          <nav className="tabs" aria-label={t.sections}>
            {SECTIONS.map(([name, icon], index) => (
              <button
                key={name}
                className={section === name ? "tab current" : "tab"}
                aria-current={section === name ? "page" : undefined}
                aria-keyshortcuts={`Control+${index + 1}`}
                title={`Ctrl+${index + 1}`}
                onClick={() => setSection(name)}
              >
                <Icon name={icon} />
                {t[name]}
              </button>
            ))}
          </nav>
        )}

        {snapshot?.call && <CallBar call={snapshot.call} busy={busy} run={run} />}
        <UpdateBar status={update} onChange={setUpdate} />

        {/* An update stops the service on purpose. */}
        {offline && update?.phase !== "installing" && (
          <div className="bar problem" role="alert">
            <Icon name="warning" />
            <div>
              <strong>{t.serviceDown}</strong>
              <p>{t.serviceDownBody}</p>
            </div>
          </div>
        )}
        {error && !offline && (
          <div className="bar problem" role="alert">
            <Icon name="warning" />
            <div>
              <strong>{t.failed}</strong>
              <p>{error}</p>
            </div>
            <button className="button" onClick={() => setError(null)}>
              {t.close}
            </button>
          </div>
        )}

        {props && <TransfersPanel {...props} />}

        {props &&
          (showPro ? (
            <ProSection {...props} />
          ) : showSettings ? (
            <SettingsSection {...props} update={update} onUpdate={setUpdate} />
          ) : !connected ? (
            <Connect
              snapshot={props.snapshot}
              busy={busy}
              run={run}
              onSettings={() => setSection("settings")}
              onPro={() => setSection("pro")}
            />
          ) : section === "messages" ? (
            <MessagesSection
              {...props}
              compose={compose}
              onCompose={setCompose}
            />
          ) : section === "calls" ? (
            <CallsSection
              {...props}
              onWrite={(number) => {
                setCompose(number);
                setSection("messages");
              }}
            />
          ) : section === "apps" ? (
            <AppsSection {...props} />
          ) : section === "photos" ? (
            <PhotosSection {...props} />
          ) : (
            <FilesSection {...props} />
          ))}
      </main>

      {dragging && (
        <div className="drop-overlay" role="status">
          <div className="drop-card">
            <Icon name="upload" size={30} />
            <strong>{t.dropFiles}</strong>
            <span>{t.dropFilesHint}</span>
          </div>
        </div>
      )}

      <div className="toast-area" role="status">
        {toast && (
          <div className="toast">
            <span>{toast.text}</span>
            {toast.undo && (
              <button
                className="button"
                onClick={() => {
                  toast.undo?.();
                  setToast(null);
                }}
              >
                {t.undo}
              </button>
            )}
            <button
              className="icon-button"
              aria-label={t.close}
              onClick={() => setToast(null)}
            >
              <Icon name="close" size={18} />
            </button>
          </div>
        )}
      </div>
    </div>
  );
}

function CallBar({
  call,
  busy,
  run,
}: {
  call: CallView;
  busy: string | null;
  run: Run;
}) {
  const ringing = call.state === "ringing" && call.incoming;
  const title =
    call.state === "ended" ? t.callEnded : ringing ? t.incomingCall : t.callingNow;
  return (
    <div className="bar call" role={ringing ? "alert" : "status"}>
      <Icon name="calls" />
      <div>
        <strong>{call.name || call.number || t.unknownNumber}</strong>
        <p>
          {title}
          {call.state === "active" &&
            ` ${clock((Date.now() - call.changedAtUnixMs) / 1000)}`}
          {call.state !== "ended" && `. ${t.callSound}`}
        </p>
      </div>
      {ringing && (
        <button
          className="button answer"
          disabled={busy === "call"}
          onClick={() => void run("call", () => callAction("answer"))}
        >
          <Icon name="calls" size={18} />
          {t.answer}
        </button>
      )}
      {call.state !== "ended" && (
        <button
          className="button danger"
          disabled={busy === "call"}
          onClick={() =>
            void run("call", () => callAction(ringing ? "reject" : "hang_up"))
          }
        >
          <Icon name="hangUp" size={18} />
          {ringing ? t.reject : t.hangUp}
        </button>
      )}
    </div>
  );
}

/** Shown while no phone is connected: wait, pair, or both. */
function Connect({
  snapshot,
  busy,
  run,
  onSettings,
  onPro,
}: {
  snapshot: Snapshot;
  busy: string | null;
  run: Run;
  onSettings: () => void;
  onPro: () => void;
}) {
  if (snapshot.pairing) {
    return (
      <Pairing
        pairing={snapshot.pairing}
        busy={busy}
        onCancel={() => void run("cancel", cancelPairing)}
      />
    );
  }
  const known = snapshot.pins > 0;
  const pair = () => void run("pair", startPairing);
  return (
    <section className="connect">
      <div className="connect-phone" aria-hidden="true">
        <span className={known ? "connect-wave" : undefined} />
      </div>
      <div>
        <h1>{known ? t.waitingTitle : t.welcomeTitle}</h1>
        <p className="lead">{known ? t.waitingBody : t.welcomeBody}</p>
        {!known && (
          <ol>
            <li>{t.step1}</li>
            <li>{t.step2}</li>
            <li>{t.step3}</li>
          </ol>
        )}
        <div className="row">
          <button
            className={known ? "button" : "button primary"}
            onClick={pair}
            disabled={busy === "pair"}
          >
            {busy === "pair" ? t.opening : known ? t.pairAnother : t.showCode}
          </button>
          <button className="button quiet" onClick={onPro}>
            {t.proGuideTitle}
          </button>
          <button className="button quiet" onClick={onSettings}>
            {t.settings}
          </button>
        </div>
      </div>
    </section>
  );
}

function Pairing({
  pairing,
  busy,
  onCancel,
}: {
  pairing: PairingView;
  busy: string | null;
  onCancel: () => void;
}) {
  const left = Math.max(0, Math.min(PAIRING_SECONDS, pairing.expiresInSecs));
  const { size, cells } = pairing.qr;
  const path = cells
    .map((dark, index) =>
      dark ? `M${index % size} ${Math.floor(index / size)}h1v1h-1z` : "",
    )
    .join("");
  return (
    <section className="connect">
      <svg
        className="qr"
        role="img"
        aria-label={t.qrLabel}
        viewBox={`-3 -3 ${size + 6} ${size + 6}`}
        shapeRendering="crispEdges"
      >
        <rect x={-3} y={-3} width={size + 6} height={size + 6} fill="#fff" />
        <path d={path} fill="#000" />
      </svg>
      <div>
        <h1>{t.scanTitle}</h1>
        <p className="lead">{t.scanBody}</p>
        <progress max={PAIRING_SECONDS} value={left} aria-hidden="true" />
        <p className="note">{t.scanLeft(left)}</p>
        <button className="button" onClick={onCancel} disabled={busy === "cancel"}>
          {t.cancel}
        </button>
      </div>
    </section>
  );
}
