// Left side of the window: the phone, its state, its music and its
// notifications. It stays in place while the sections change on the right.

import { useEffect, useRef, useState } from "react";
import {
  clearNotifications,
  dismissNotification,
  mediaControl,
  muteApp,
  openProGuide,
  phoneKey,
  quickControl,
  replyNotification,
  startMirror,
  stopMirror,
} from "./bridge";
import { locale, t } from "./i18n";
import { ago, clock, Icon } from "./parts";
import { useWallpaper } from "./wallpaper";
import type { Run } from "./App";
import type { MediaView, NotificationView, Snapshot, StatusView } from "./types";

export function PhonePane({
  snapshot,
  busy,
  run,
}: {
  snapshot: Snapshot;
  busy: string | null;
  run: Run;
}) {
  const { session, mirror, status, media } = snapshot;
  const wallpaper = useWallpaper(session?.peerId ?? "", status?.wallpaper ?? "");
  if (!session) return null;
  const toggleScreen = () =>
    void run("screen", mirror ? stopMirror : startMirror);

  return (
    <aside
      className={wallpaper ? "phone-pane pictured" : "phone-pane"}
      style={
        wallpaper
          ? ({
              "--home": `url("${wallpaper.home}")`,
              "--shade": wallpaper.shade,
            } as React.CSSProperties)
          : undefined
      }
      aria-label={session.peerName}
    >
      <div className="phone-card">
        <PhoneFigure
          open={mirror !== null}
          picture={wallpaper?.lock}
          busy={busy === "screen"}
          onToggle={toggleScreen}
        />
        <div className="phone-facts">
          <h2>{session.peerName}</h2>
          <p className="live">
            <Icon name="check" size={16} /> {t.connected}
          </p>
          {status && (
            <>
              <Battery status={status} />
              <p>
                <Icon name="wifi" size={18} />
                <span>{status.wifi ? t.wifiSignal(status.wifiBars) : t.wifiOff}</span>
              </p>
            </>
          )}
        </div>
      </div>

      <button
        className={mirror ? "button wide-button" : "button primary wide-button"}
        onClick={toggleScreen}
        disabled={busy === "screen"}
      >
        <Icon name="screen" />
        {busy === "screen" && !mirror
          ? t.waitingForPhone
          : mirror
            ? t.closeScreen
            : t.openScreen}
      </button>
      {busy === "screen" && !mirror && <p className="note">{t.screenPrompt}</p>}
      <button
        className="button wide-button"
        onClick={() => void openProGuide()}
      >
        <Icon name="window" />
        {t.proGuideButton}
      </button>
      {mirror && (
        <div className="nav-keys" role="group" aria-label={t.screenOpen}>
          {(["back", "home", "recents"] as const).map((key) => (
            <button
              key={key}
              className="button"
              onClick={() => void run(`key-${key}`, () => phoneKey(key))}
            >
              <Icon name={key} size={18} />
              {t[key]}
            </button>
          ))}
        </div>
      )}

      {status && (
        <QuickControls
          status={status}
          finding={snapshot.finding}
          busy={busy}
          run={run}
        />
      )}
      {media && <MediaCard media={media} run={run} />}
      <Notifications
        notifications={snapshot.notifications}
        history={snapshot.history}
        busy={busy}
        run={run}
      />
    </aside>
  );
}

/** The phone itself, showing its lock screen with the time. It is the largest button of the pane. */
function PhoneFigure({
  open,
  picture,
  busy,
  onToggle,
}: {
  open: boolean;
  /** Lock screen picture. */
  picture?: string;
  busy: boolean;
  onToggle: () => void;
}) {
  const now = new Date();
  return (
    <button
      className={open ? "phone-figure open" : "phone-figure"}
      onClick={onToggle}
      disabled={busy}
      aria-label={open ? t.closeScreen : t.openScreen}
    >
      <span
        className={picture ? "phone-glass pictured" : "phone-glass"}
        style={
          picture
            ? ({ "--lock": `url("${picture}")` } as React.CSSProperties)
            : undefined
        }
        aria-hidden="true"
      >
        <span className="phone-time">
          {now.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })}
        </span>
        <span className="phone-date">
          {now.toLocaleDateString(locale, { weekday: "short", day: "numeric" })}
        </span>
      </span>
    </button>
  );
}

export function Battery({ status }: { status: StatusView }) {
  const note = status.charging
    ? t.charging
    : status.batteryLow
      ? t.batteryLow
      : "";
  return (
    <p className={status.batteryLow && !status.charging ? "warn" : undefined}>
      <span className="battery" aria-hidden="true">
        <span style={{ width: `${status.batteryPercent}%` }} />
      </span>
      <span>
        {t.battery(status.batteryPercent)}
        {note && `, ${note}`}
      </span>
    </p>
  );
}

export function QuickControls({
  status,
  finding,
  busy,
  run,
}: {
  status: StatusView;
  finding: boolean;
  busy: string | null;
  run: Run;
}) {
  const modes = [
    ["normal", "sound", t.soundNormal],
    ["vibrate", "vibrate", t.soundVibrate],
    ["silent", "silent", t.soundSilent],
  ] as const;
  return (
    <section className="quick">
      <div className="quick-tiles">
        <button
          className={status.dnd ? "tile on" : "tile"}
          aria-pressed={status.dnd}
          disabled={busy === "dnd"}
          onClick={() =>
            void run("dnd", () => quickControl(status.dnd ? "dnd_off" : "dnd_on"))
          }
        >
          <Icon name="moon" />
          <span>
            <strong>{t.dnd}</strong>
            <small>{status.dnd ? t.on : t.off}</small>
          </span>
        </button>
        <button
          className={finding ? "tile on" : "tile"}
          aria-pressed={finding}
          title={t.findPhoneHint}
          disabled={busy === "find"}
          onClick={() =>
            void run("find", () =>
              quickControl(finding ? "ring_stop" : "ring_start"),
            )
          }
        >
          <Icon name="find" />
          <span>
            <strong>{finding ? t.stopRinging : t.findPhone}</strong>
            <small>{finding ? t.ringing : t.off}</small>
          </span>
        </button>
      </div>
      <div className="segments" role="radiogroup" aria-label={t.soundMode}>
        {modes.map(([mode, icon, label]) => (
          <button
            key={mode}
            role="radio"
            aria-checked={status.ringer === mode}
            onClick={() =>
              void run("ringer", () => quickControl(`ringer_${mode}`))
            }
          >
            <Icon name={icon} size={18} />
            {label}
          </button>
        ))}
      </div>
      <Volume status={status} run={run} />
    </section>
  );
}

function Volume({ status, run }: { status: StatusView; run: Run }) {
  // While the user drags, the slider follows the hand and not the phone.
  const [draft, setDraft] = useState<number | null>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  if (status.volumeMax === 0) return null;
  const value = draft ?? status.volume;
  return (
    <label className="slider">
      <Icon name="volume" />
      <span className="sr-only">{t.volume}</span>
      <input
        type="range"
        min={0}
        max={status.volumeMax}
        value={value}
        style={{ "--fill": `${(value / status.volumeMax) * 100}%` } as React.CSSProperties}
        onChange={(event) => {
          const next = Number(event.target.value);
          setDraft(next);
          window.clearTimeout(timer.current);
          timer.current = window.setTimeout(() => {
            void run("volume", () => quickControl("volume", next)).then(() =>
              setDraft(null),
            );
          }, 250);
        }}
      />
    </label>
  );
}

export function MediaCard({ media, run }: { media: MediaView; run: Run }) {
  const [draft, setDraft] = useState<number | null>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const live =
    media.positionMs + (media.playing ? Date.now() - media.receivedAtUnixMs : 0);
  const position = draft ?? Math.max(0, Math.min(live, media.durationMs || live));
  return (
    <section className="media" aria-label={t.media}>
      <div className="media-text">
        <strong>{media.title}</strong>
        {media.artist && <span>{media.artist}</span>}
      </div>
      <div className="media-buttons">
        <button
          className="icon-button"
          aria-label={t.previous}
          title={t.previous}
          onClick={() => void run("media", () => mediaControl("previous"))}
        >
          <Icon name="previous" />
        </button>
        <button
          className="icon-button filled"
          aria-label={media.playing ? t.pause : t.play}
          title={media.playing ? t.pause : t.play}
          onClick={() =>
            void run("media", () => mediaControl(media.playing ? "pause" : "play"))
          }
        >
          <Icon name={media.playing ? "pause" : "play"} />
        </button>
        <button
          className="icon-button"
          aria-label={t.next}
          title={t.next}
          onClick={() => void run("media", () => mediaControl("next"))}
        >
          <Icon name="next" />
        </button>
      </div>
      {media.durationMs > 0 && (
        <div className="media-progress">
          <span>{clock(position / 1000)}</span>
          <input
            type="range"
            aria-label={t.position}
            aria-valuetext={clock(position / 1000)}
            min={0}
            max={media.durationMs}
            step={1000}
            value={position}
            style={{ "--fill": `${(position / media.durationMs) * 100}%` } as React.CSSProperties}
            onChange={(event) => {
              const next = Number(event.target.value);
              setDraft(next);
              window.clearTimeout(timer.current);
              timer.current = window.setTimeout(() => {
                void run("media", () => mediaControl("seek", next)).then(() =>
                  window.setTimeout(() => setDraft(null), 700),
                );
              }, 250);
            }}
          />
          <span>{clock(media.durationMs / 1000)}</span>
        </div>
      )}
    </section>
  );
}

function Notifications({
  notifications,
  history,
  busy,
  run,
}: {
  notifications: NotificationView[];
  history: NotificationView[];
  busy: string | null;
  run: Run;
}) {
  return (
    <section className="notifications" aria-labelledby="notifications-title">
      <header>
        <h2 id="notifications-title">{t.notifications}</h2>
        {notifications.some((item) => !item.ongoing) && (
          <button
            className="button quiet"
            disabled={busy === "clear"}
            onClick={() => void run("clear", clearNotifications)}
          >
            {t.clearAll}
          </button>
        )}
      </header>
      {notifications.length === 0 ? (
        <p className="note">
          {t.noNotifications}
          {history.length === 0 && ` ${t.noNotificationsHint}`}
        </p>
      ) : (
        <ul>
          {notifications.map((item) => (
            <Notification key={item.key} item={item} run={run} />
          ))}
        </ul>
      )}
      {history.length > 0 && (
        <details>
          <summary>{t.earlier(history.length)}</summary>
          <ul>
            {history.map((item) => (
              <li key={`${item.key}-${item.postedAtUnixMs}`} className="notification past">
                <NotificationText item={item} />
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}

function NotificationText({ item }: { item: NotificationView }) {
  return (
    <>
      <p className="notification-app">
        <span>{item.app}</span>
        <time>{ago(item.postedAtUnixMs)}</time>
      </p>
      {item.title && <strong>{item.title}</strong>}
      {item.text && <p className="notification-text">{item.text}</p>}
    </>
  );
}

function Notification({ item, run }: { item: NotificationView; run: Run }) {
  const [replying, setReplying] = useState(false);
  const [text, setText] = useState("");
  return (
    <li className="notification">
      <NotificationText item={item} />
      {replying ? (
        <form
          className="inline-form"
          onSubmit={(event) => {
            event.preventDefault();
            const body = text.trim();
            if (!body) return;
            void run("reply", () =>
              replyNotification(item.key, item.replyActionIndex, body),
            ).then((sent) => {
              // Keep the words when the phone did not take them.
              if (sent) {
                setText("");
                setReplying(false);
              }
            });
          }}
        >
          <input
            autoFocus
            className="field"
            value={text}
            aria-label={t.writeReply}
            placeholder={t.writeReply}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") setReplying(false);
            }}
          />
          <button className="button primary" type="submit">
            {t.send}
          </button>
        </form>
      ) : (
        <div className="notification-actions">
          {item.replyActionIndex >= 0 && (
            <button className="button quiet" onClick={() => setReplying(true)}>
              {t.reply}
            </button>
          )}
          {!item.ongoing && (
            <button
              className="button quiet"
              onClick={() =>
                void run("dismiss", () => dismissNotification(item.key))
              }
            >
              {t.dismiss}
            </button>
          )}
          {item.package && (
            <button
              className="button quiet"
              onClick={() =>
                void run(
                  "mute",
                  () => muteApp(item.package, item.app, true),
                  {
                    text: t.muted(item.app),
                    undo: () =>
                      void run("mute", () => muteApp(item.package, item.app, false)),
                  },
                )
              }
            >
              {t.mute}
            </button>
          )}
        </div>
      )}
    </li>
  );
}
