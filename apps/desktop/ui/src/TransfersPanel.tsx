import {
  cancelTransfer,
  clearTransfers,
  retryTransfer,
  showInFolder,
} from "./bridge";
import { errorText, t } from "./i18n";
import { bytes, Icon } from "./parts";
import type { SectionProps } from "./App";
import type { TransferView } from "./types";

function stateLabel(item: TransferView): string {
  switch (item.state) {
    case "queued":
      return t.transferQueued;
    case "running":
      return t.transferRunning;
    case "done":
      return t.transferDone;
    case "failed":
      return t.transferFailed;
    case "cancelled":
      return t.transferCancelled;
  }
}

function kindLabel(item: TransferView): string {
  if (item.kind === "upload") return t.transferKindUpload;
  if (item.kind === "photo") return t.transferKindPhoto;
  return t.transferKindDownload;
}

export function TransfersPanel({ snapshot, busy, run, fail }: SectionProps) {
  const { transfers } = snapshot;
  if (transfers.length === 0) return null;
  const hasFinished = transfers.some(
    (item) =>
      item.state === "done" || item.state === "failed" || item.state === "cancelled",
  );
  return (
    <section className="transfers card" aria-label={t.transfers}>
      <header className="transfers-head">
        <h2>{t.transfers}</h2>
        {hasFinished && (
          <button
            className="button quiet"
            disabled={busy === "transfers-clear"}
            onClick={() => void run("transfers-clear", clearTransfers)}
          >
            {t.transfersClear}
          </button>
        )}
      </header>
      <ul className="transfer-list">
        {transfers.map((item) => {
          const active = item.state === "queued" || item.state === "running";
          const doneFolder =
            item.state === "done" && item.kind !== "upload" ? item.result : "";
          const percent =
            item.totalBytes > 0
              ? Math.min(100, Math.round((item.doneBytes / item.totalBytes) * 100))
              : 0;
          const meta =
            item.state === "failed" && item.error
              ? errorText(item.error)
              : item.state === "done" && item.result
                ? t.savedTo(item.result)
                : item.state === "running"
                  ? item.totalBytes > 0
                    ? `${bytes(item.doneBytes)} / ${bytes(item.totalBytes)} · ${percent}%`
                    : bytes(item.doneBytes)
                  : [kindLabel(item), item.detail].filter(Boolean).join(" · ");
          return (
            <li key={item.id} className={`transfer ${item.state}`}>
              <span className="transfer-icon" aria-hidden="true">
                <Icon name={item.kind === "upload" ? "upload" : "save"} size={20} />
              </span>
              <div className="transfer-main">
                <div className="transfer-title">
                  <strong>{item.name}</strong>
                  <span className="transfer-state">
                    {item.state === "running" && item.totalBytes > 0
                      ? `${percent}%`
                      : stateLabel(item)}
                  </span>
                </div>
                {(item.state === "queued" ||
                  item.state === "running" ||
                  item.state === "done") &&
                  (item.totalBytes > 0 ? (
                    <progress
                      max={item.totalBytes}
                      value={item.state === "done" ? item.totalBytes : item.doneBytes}
                      aria-label={`${t.transferProgress}: ${item.name}`}
                    />
                  ) : item.state === "running" ? (
                    <progress aria-label={`${t.transferProgress}: ${item.name}`} />
                  ) : null)}
                <span className="transfer-meta">{meta}</span>
              </div>
              <div className="transfer-actions">
                {active ? (
                  <button
                    className="button quiet"
                    disabled={busy === `transfer-${item.id}`}
                    onClick={() =>
                      void run(`transfer-${item.id}`, () => cancelTransfer(item.id))
                    }
                  >
                    {t.cancel}
                  </button>
                ) : item.state === "failed" || item.state === "cancelled" ? (
                  <button
                    className="button quiet"
                    disabled={busy === `transfer-${item.id}`}
                    onClick={() =>
                      void run(`transfer-${item.id}`, () => retryTransfer(item.id))
                    }
                  >
                    {t.retry}
                  </button>
                ) : doneFolder ? (
                  <button
                    className="button quiet"
                    onClick={() => void showInFolder(doneFolder).catch(fail)}
                  >
                    {t.openFolder}
                  </button>
                ) : null}
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
