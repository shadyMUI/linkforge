import { useCallback, useEffect, useState } from "react";
import {
  closeAppWindow,
  launchApp,
  listApps,
  startAppWindow,
  startMirror,
} from "./bridge";
import { errorText, locale, t } from "./i18n";
import { Avatar, Empty, Icon, SectionHead } from "./parts";
import type { SectionProps } from "./App";
import type { AppView } from "./types";

// The list is large and changes rarely: keep it while the phone stays the same.
let cache: { peer: string; apps: AppView[] } | null = null;

export function AppsSection({ snapshot, busy, run }: SectionProps) {
  const peer = snapshot.session?.peerId ?? "";
  const pro = snapshot.session?.tier === "pro";
  const windows = snapshot.windows ?? [];
  const [apps, setApps] = useState<AppView[] | null>(
    cache?.peer === peer ? cache.apps : null,
  );
  const [problem, setProblem] = useState<string | null>(null);
  const [query, setQuery] = useState("");

  const load = useCallback(() => {
    setProblem(null);
    listApps().then(
      (list) => {
        cache = { peer, apps: list };
        setApps(list);
      },
      (failure) => setProblem(errorText(failure)),
    );
  }, [peer]);

  useEffect(() => {
    if (cache?.peer !== peer) load();
  }, [peer, load]);

  async function open(app: AppView) {
    // With Pro Mode each app gets its own window, so several apps can run
    // together; tapping two apps opens two live streams at the same time.
    if (pro) {
      await openWindow(app);
      return;
    }
    const opened = await run(`app-${app.package}`, () => launchApp(app.package), {
      text: t.appOpened(app.label),
    });
    if (opened && !snapshot.mirror) {
      await run("screen", startMirror);
    }
  }

  async function openWindow(app: AppView) {
    await run(
      `window-${app.package}`,
      () => startAppWindow(app.package, app.label),
      { text: t.appWindowOpened(app.label) },
    );
  }

  async function closeWindow(packageName: string) {
    await run(`close-window-${packageName}`, () => closeAppWindow(packageName));
  }

  const isOpen = (packageName: string) =>
    windows.some((item) => item.package === packageName);

  const wanted = query.trim().toLocaleLowerCase(locale);
  const shown = (apps ?? []).filter((app) =>
    app.label.toLocaleLowerCase(locale).includes(wanted),
  );

  return (
    <section className="section">
      <SectionHead title={t.apps}>
        <div className="search">
          <Icon name="search" />
          <input
            className="field"
            type="search"
            value={query}
            aria-label={t.searchApps}
            placeholder={t.searchApps}
            onChange={(event) => setQuery(event.target.value)}
          />
        </div>
        <button className="button" onClick={load}>
          <Icon name="refresh" size={18} />
          {t.refresh}
        </button>
      </SectionHead>
      <p className="note">{pro ? t.appsHintPro : t.appsHint}</p>
      {windows.length > 0 && (
        <div className="open-windows" role="group" aria-label={t.openWindows}>
          <span className="open-windows-title">{t.openWindows}</span>
          <ul>
            {windows.map((item) => {
              const name = item.label || item.package;
              return (
                <li key={item.package}>
                  <div className="window-chip">
                    <Icon name="window" size={16} />
                    <span>{name}</span>
                    <button
                      className="icon-button"
                      aria-label={t.closeWindow(name)}
                      title={t.closeWindow(name)}
                      disabled={busy === `close-window-${item.package}`}
                      onClick={() => void closeWindow(item.package)}
                    >
                      <Icon name="close" size={16} />
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
          {pro && <p className="note">{t.windowsHint}</p>}
        </div>
      )}
      {problem ? (
        <Empty icon="apps" title={t.failed} hint={problem} />
      ) : apps === null ? (
        <p className="note" role="status">
          {t.loading}
        </p>
      ) : shown.length === 0 ? (
        <Empty icon="apps" title={t.noApps} />
      ) : (
        <ul className="app-grid">
          {shown.map((app) => {
            const opened = isOpen(app.package);
            return (
              <li key={app.package} className="app-cell">
                <button
                  className="app-tile"
                  aria-label={t.openApp(app.label)}
                  disabled={busy === `app-${app.package}`}
                  onClick={() => void open(app)}
                >
                  {app.icon ? (
                    <img src={`data:image/webp;base64,${app.icon}`} alt="" />
                  ) : (
                    <Avatar name={app.label} />
                  )}
                  <span>{app.label}</span>
                </button>
                <button
                  className={opened ? "app-window open" : "app-window"}
                  aria-pressed={opened}
                  aria-label={
                    opened ? t.closeWindow(app.label) : t.openAppWindow(app.label)
                  }
                  title={
                    opened ? t.closeWindow(app.label) : t.openAppWindow(app.label)
                  }
                  disabled={busy === `window-${app.package}`}
                  onClick={() =>
                    void (opened ? closeWindow(app.package) : openWindow(app))
                  }
                >
                  <Icon name={opened ? "close" : "window"} size={16} />
                  <span>{opened ? t.windowOpen : t.ownWindow}</span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
