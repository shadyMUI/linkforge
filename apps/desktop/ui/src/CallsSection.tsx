import { useCallback, useEffect, useState } from "react";
import { callLog, dial } from "./bridge";
import { ContactPicker } from "./ContactPicker";
import { errorText, t } from "./i18n";
import { ago, clock, Empty, Icon, SectionHead } from "./parts";
import type { SectionProps } from "./App";
import type { CallLogView } from "./types";

export function CallsSection({
  snapshot,
  busy,
  run,
  onWrite,
}: SectionProps & { onWrite: (number: string) => void }) {
  const [calls, setCalls] = useState<CallLogView[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const load = useCallback(() => {
    callLog().then(
      (list) => {
        setCalls(list);
        setProblem(null);
      },
      (failure) => setProblem(errorText(failure)),
    );
  }, []);

  // Read the log on open, and again when a call starts or ends.
  const live = snapshot.call !== null;
  useEffect(load, [live, load]);

  const call = (number: string) => void run("dial", () => dial(number));

  return (
    <section className="section">
      <SectionHead title={t.calls}>
        <button className="button" onClick={load}>
          <Icon name="refresh" size={18} />
          {t.refresh}
        </button>
      </SectionHead>
      <div className="card">
        <ContactPicker
          label={t.callSearch}
          action="calls"
          onPick={(contact) => call(contact.number)}
        />
        <p className="note">{t.callSound}</p>
      </div>
      <h2 className="group-title">{t.recentCalls}</h2>
      {problem ? (
        <Empty icon="calls" title={t.failed} hint={problem} />
      ) : calls === null ? (
        <p className="note" role="status">
          {t.loading}
        </p>
      ) : calls.length === 0 ? (
        <Empty icon="calls" title={t.noCalls} hint={t.noCallsHint} />
      ) : (
        <ul className="rows card">
          {calls.map((item) => {
            const who = item.name || item.number || t.unknownNumber;
            return (
              <li key={item.id} className="row">
                <span className={item.missed ? "call-kind warn" : "call-kind"}>
                  <Icon
                    name={
                      item.missed
                        ? "missed"
                        : item.incoming
                          ? "incoming"
                          : "outgoing"
                    }
                  />
                </span>
                <span className="row-main">
                  <strong>{who}</strong>
                  <span className={item.missed ? "warn" : undefined}>
                    {item.missed ? t.missed : item.incoming ? t.incoming : t.outgoing}
                    {item.durationSecs > 0 && `, ${clock(item.durationSecs)}`}
                  </span>
                </span>
                <time className="row-side">{ago(item.startedAtUnixMs)}</time>
                {item.number && (
                  <>
                    <button
                      className="icon-button"
                      aria-label={t.messageWho(who)}
                      title={t.messageWho(who)}
                      onClick={() => onWrite(item.number)}
                    >
                      <Icon name="messages" />
                    </button>
                    <button
                      className="icon-button"
                      aria-label={t.callWho(who)}
                      title={t.callWho(who)}
                      disabled={live || busy === "dial"}
                      onClick={() => call(item.number)}
                    >
                      <Icon name="calls" />
                    </button>
                  </>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
