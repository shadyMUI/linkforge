import { useState } from "react";
import {
  checkUpdate,
  disconnect,
  forgetPhones,
  installUpdate,
  muteApp,
  ping,
  setClipboard,
  setLanguage,
} from "./bridge";
import {
  chosenLanguage,
  errorText,
  LANGUAGES,
  rememberLanguage,
  t,
  type Language,
} from "./i18n";
import { bytes, clock, Dialog, SectionHead } from "./parts";
import { updateCanRetry, updateLine, updatePercent } from "./Updates";
import type { SectionProps } from "./App";
import type { UpdateStatus } from "./types";

export function SettingsSection({
  snapshot,
  busy,
  run,
  fail,
  onOpenPro,
  update,
  onUpdate,
}: SectionProps & {
  update: UpdateStatus | null;
  onUpdate: (status: UpdateStatus) => void;
}) {
  const { session, settings, device, status } = snapshot;
  const [latency, setLatency] = useState<number | null>(null);
  const [forgetting, setForgetting] = useState(false);
  const [checking, setChecking] = useState(false);
  const [updateProblem, setUpdateProblem] = useState<string | null>(null);

  const check = () => {
    setChecking(true);
    setUpdateProblem(null);
    checkUpdate()
      .then(onUpdate, (failure) => setUpdateProblem(errorText(failure)))
      .finally(() => setChecking(false));
  };

  const install = () => {
    setUpdateProblem(null);
    installUpdate().then(onUpdate, (failure) => setUpdateProblem(errorText(failure)));
  };

  const details: [string, string][] = [
    [t.pcName, device.name],
    [t.address, device.lanAddress ? `${device.lanAddress}:${device.port}` : "—"],
    [t.pcKey, device.fingerprint],
  ];
  if (session) {
    details.push(
      [t.phoneKey, session.peerFingerprint],
      [t.mode, session.tier === "pro" ? "Pro" : "Base"],
      [t.connectedFor, clock(session.connectedSecs)],
    );
  }
  details.push([t.version, device.version]);

  const shortcuts: [string, string][] = [
    ["Ctrl + 1 … 7", t.shortcutSections],
    ["Ctrl + P", t.shortcutScreen],
    ["F11", t.shortcutFull],
    ["Ctrl + Shift + B", t.shortcutBack],
    ["Ctrl + Shift + H", t.shortcutHome],
    ["Ctrl + Shift + R", t.shortcutRecents],
  ];

  // The service needs the language too, for the phone screen window.
  const pickLanguage = (picked: Language | "") => {
    setLanguage(picked).then(() => {
      rememberLanguage(picked || null);
      window.location.hash = "settings";
      window.location.reload();
    }, fail);
  };

  return (
    <section className="section narrow">
      <SectionHead title={t.settings} />

      {session && (
        <div className="card setting">
          <div>
            <h2>{session.peerName}</h2>
            <p>
              {status && status.storageFreeBytes > 0
                ? t.freeSpace(bytes(status.storageFreeBytes))
                : t.thisPhone}
              . {t.disconnectHint}
            </p>
          </div>
          <button
            className="button"
            disabled={busy === "disconnect"}
            onClick={() => void run("disconnect", disconnect)}
          >
            {t.disconnect}
          </button>
        </div>
      )}

      <div className="card setting">
        <div>
          <h2 id="clipboard-title">{t.clipboardTitle}</h2>
          <p id="clipboard-body">{t.clipboardBody}</p>
        </div>
        <button
          className="switch"
          role="switch"
          aria-checked={settings.clipboard}
          aria-labelledby="clipboard-title"
          aria-describedby="clipboard-body"
          disabled={busy === "clipboard"}
          onClick={() =>
            void run("clipboard", () => setClipboard(!settings.clipboard))
          }
        >
          <span className="switch-track" aria-hidden="true" />
          {settings.clipboard ? t.on : t.off}
        </button>
      </div>

      <div className="card setting">
        <div>
          <h2 id="language-title">{t.language}</h2>
          <p id="language-body">{t.languageBody}</p>
        </div>
        <select
          className="select"
          aria-labelledby="language-title"
          aria-describedby="language-body"
          value={chosenLanguage() ?? ""}
          onChange={(event) => pickLanguage(event.target.value as Language | "")}
        >
          <option value="">{t.languageAuto}</option>
          {Object.entries(LANGUAGES).map(([code, name]) => (
            <option key={code} value={code} lang={code}>
              {name}
            </option>
          ))}
        </select>
      </div>

      <div className="card setting">
        <div>
          <h2>{t.updatesTitle}</h2>
          <p>{t.updatesBody}</p>
          <p className="note" role="status">
            {updateLine(update, device.version)}
          </p>
          {update?.phase === "downloading" && (
            <progress max={100} value={updatePercent(update)} aria-hidden="true" />
          )}
          {updateProblem && (
            <p className="note warn" role="alert">
              {updateProblem}
            </p>
          )}
        </div>
        <div className="row">
          {update && (update.phase === "available" || updateCanRetry(update)) && (
            <button className="button primary" onClick={install}>
              {updateCanRetry(update) ? t.retry : t.updateNow}
            </button>
          )}
          <button
            className="button"
            disabled={checking || update?.phase === "checking"}
            onClick={check}
          >
            {checking || update?.phase === "checking"
              ? t.checkingUpdates
              : t.checkUpdates}
          </button>
        </div>
      </div>

      <div className="card">
        <h2>{t.mutedTitle}</h2>
        {settings.mutedApps.length === 0 ? (
          <p className="note">{t.mutedNone}</p>
        ) : (
          <ul className="rows">
            {settings.mutedApps.map((app) => (
              <li key={app.package} className="row">
                <span className="row-main">
                  <strong>{app.name}</strong>
                </span>
                <button
                  className="button"
                  aria-label={t.unmuteApp(app.name)}
                  onClick={() =>
                    void run("mute", () => muteApp(app.package, app.name, false))
                  }
                >
                  {t.unmute}
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>

      {snapshot.pins > 0 && (
        <div className="card setting">
          <div>
            <h2>{t.forgetTitle}</h2>
            <p>{t.forgetBody(snapshot.pins)}</p>
          </div>
          <button className="button danger" onClick={() => setForgetting(true)}>
            {t.forget}
          </button>
        </div>
      )}

      <div className="card setting">
        <div>
          <h2>{t.proGuideTitle}</h2>
          <p>{t.proGuideBody}</p>
        </div>
        <button className="button" onClick={onOpenPro}>
          {t.proGuideButton}
        </button>
      </div>

      <div className="card">
        <h2>{t.shortcuts}</h2>
        <dl className="pairs">
          {shortcuts.map(([keys, text]) => (
            <div key={keys}>
              <dt>{text}</dt>
              <dd>
                <kbd>{keys}</kbd>
              </dd>
            </div>
          ))}
        </dl>
      </div>

      <details className="card">
        <summary>
          <h2>{t.technical}</h2>
          <span>{t.technicalHint}</span>
        </summary>
        <dl className="pairs">
          {details.map(([name, value]) => (
            <div key={name}>
              <dt>{name}</dt>
              <dd className="selectable">{value}</dd>
            </div>
          ))}
          {session && (
            <div>
              <dt>{t.response}</dt>
              <dd>
                {latency ?? session.rttMs} ms{" "}
                <button
                  className="button quiet"
                  onClick={() => ping().then(setLatency, fail)}
                >
                  {t.test}
                </button>
              </dd>
            </div>
          )}
        </dl>
      </details>
      <p className="note">{t.privacy}</p>

      {forgetting && (
        <Dialog title={t.forgetConfirmTitle} onClose={() => setForgetting(false)}>
          <p>{t.forgetConfirmBody}</p>
          <footer className="dialog-actions">
            <button className="button" autoFocus onClick={() => setForgetting(false)}>
              {t.cancel}
            </button>
            <button
              className="button danger"
              onClick={() => {
                setForgetting(false);
                void run("forget", forgetPhones);
              }}
            >
              {t.forget}
            </button>
          </footer>
        </Dialog>
      )}
    </section>
  );
}
