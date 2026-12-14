// The small card that opens from the icon beside the clock. It shows the phone
// at a glance; everything else is one click away in the LinkForge window.

import { useCallback, useEffect, useRef, useState } from "react";
import {
  closeCard,
  fitCard,
  getSnapshot,
  openWindow,
  quit,
  startMirror,
  stopMirror,
} from "./bridge";
import type { Run } from "./App";
import { errorText, t } from "./i18n";
import { ago, Icon } from "./parts";
import { Battery, MediaCard, QuickControls } from "./PhonePane";
import type { Snapshot } from "./types";

const POLL_MS = 1000;
const RECENT = 3;

export default function Card({ first }: { first: boolean }) {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const card = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const refresh = () =>
      getSnapshot()
        .then(setSnapshot, () => setSnapshot(null))
        .finally(() => setReady(true));
    void refresh();
    const timer = window.setInterval(() => void refresh(), POLL_MS);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") void closeCard();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  // The window follows the content. Its first size also makes it visible.
  useEffect(() => {
    if (!ready || !card.current) return;
    const element = card.current;
    const fit = () => void fitCard(Math.ceil(element.offsetHeight));
    const observer = new ResizeObserver(fit);
    observer.observe(element);
    return () => observer.disconnect();
  }, [ready]);

  const run: Run = useCallback(async (name, call) => {
    setBusy(name);
    try {
      setSnapshot(await call());
      setError(null);
      return true;
    } catch (failure) {
      setError(errorText(failure));
      return false;
    } finally {
      setBusy((current) => (current === name ? null : current));
    }
  }, []);

  if (!ready) return null;
  const { session = null, status = null, media = null, mirror = null } = snapshot ?? {};
  const notifications = snapshot?.notifications ?? [];

  return (
    <div className="tray-card" ref={card}>
      {first && (
        <p className="tray-first" role="status">
          {t.trayFirst}
        </p>
      )}

      <header className="phone-facts">
        <h1>{session?.peerName ?? t.waitingTitle}</h1>
        {session && status ? (
          <Battery status={status} />
        ) : (
          <p>{session ? t.connected : snapshot?.pins ? t.trayWaiting : t.noPhone}</p>
        )}
      </header>

      {error && (
        <p className="note warn" role="alert">
          {error}
        </p>
      )}

      {session && (
        <>
          <button
            className={mirror ? "button wide-button" : "button primary wide-button"}
            disabled={busy === "screen"}
            onClick={() =>
              void run("screen", mirror ? stopMirror : startMirror).then((done) => {
                if (done) void closeCard();
              })
            }
          >
            <Icon name="screen" />
            {busy === "screen" && !mirror
              ? t.waitingForPhone
              : mirror
                ? t.closeScreen
                : t.openScreen}
          </button>
          {busy === "screen" && !mirror && <p className="note">{t.screenPrompt}</p>}

          {status && (
            <QuickControls
              status={status}
              finding={snapshot?.finding ?? false}
              busy={busy}
              run={run}
            />
          )}
          {media && <MediaCard media={media} run={run} />}

          <button className="tray-notifications" onClick={() => void openWindow()}>
            <span className="tray-count">
              <span>{t.notifications}</span>
              <strong>{notifications.length}</strong>
            </span>
            {notifications.slice(0, RECENT).map((item) => (
              <span key={item.key} className="tray-line">
                <span>
                  {item.app}
                  {item.title && `: ${item.title}`}
                </span>
                <time>{ago(item.postedAtUnixMs)}</time>
              </span>
            ))}
          </button>
        </>
      )}

      <footer>
        <button className="button" onClick={() => void openWindow()}>
          {t.openLinkForge}
        </button>
        <button className="button quiet" title={t.quitHint} onClick={() => void quit()}>
          {t.quit}
        </button>
      </footer>
    </div>
  );
}
