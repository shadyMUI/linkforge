// GitHub release updates: a quiet bar when a new version is ready and the
// state line of the Settings card.

import { useCallback, useEffect, useState } from "react";
import { installUpdate, updateStatus } from "./bridge";
import { errorText, t } from "./i18n";
import { Icon } from "./parts";
import type { UpdateStatus } from "./types";

/// The shell checks GitHub every six hours; while the window is open this
/// only asks the shell for its last state, without any network traffic.
const POLL_MS = 2500;

export function useUpdateStatus(): [
  UpdateStatus | null,
  (status: UpdateStatus) => void,
] {
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  const refresh = useCallback(() => {
    updateStatus().then(setStatus, () => {});
  }, []);
  useEffect(() => {
    refresh();
    const timer = window.setInterval(refresh, POLL_MS);
    return () => window.clearInterval(timer);
  }, [refresh]);
  return [status, setStatus];
}

export function updatePercent(status: UpdateStatus): number {
  if (status.total <= 0) return 0;
  return Math.max(0, Math.min(100, Math.round((status.progress / status.total) * 100)));
}

/** One line for the Settings card. */
export function updateLine(
  status: UpdateStatus | null,
  fallbackVersion: string,
): string {
  if (!status) return `${t.version} ${fallbackVersion}`;
  const version = status.current || fallbackVersion;
  switch (status.phase) {
    case "checking":
      return t.checkingUpdates;
    case "available":
      return t.updateAvailable(status.version ?? "");
    case "downloading":
      return t.downloadingUpdate(updatePercent(status));
    case "installing":
      return t.installingUpdate;
    case "uptodate":
      return `${t.version} ${version}. ${t.upToDate}`;
    case "error":
      return status.error || t.updateFailed;
    default:
      return `${t.version} ${version}`;
  }
}

/** Bar at the top of the window when a newer release is ready. */
export function UpdateBar({
  status,
  onChange,
}: {
  status: UpdateStatus | null;
  onChange: (status: UpdateStatus) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  if (!status) return null;
  if (
    status.phase !== "available" &&
    status.phase !== "downloading" &&
    status.phase !== "installing"
  ) {
    return null;
  }
  const percent = updatePercent(status);
  const start = () => {
    setBusy(true);
    setProblem(null);
    installUpdate().then(
      (next) => {
        onChange(next);
        setBusy(false);
      },
      (failure) => {
        setProblem(errorText(failure));
        setBusy(false);
      },
    );
  };
  return (
    <div className="bar update" role="status">
      <Icon name="save" />
      <div>
        <strong>
          {status.phase === "available"
            ? t.updateAvailable(status.version ?? "")
            : status.phase === "downloading"
              ? t.downloadingUpdate(percent)
              : t.installingUpdate}
        </strong>
        {status.phase === "downloading" && (
          <progress max={100} value={percent} aria-hidden="true" />
        )}
        {problem && <p role="alert">{problem}</p>}
      </div>
      {status.phase === "available" && (
        <button className="button primary" disabled={busy} onClick={start}>
          {t.updateNow}
        </button>
      )}
    </div>
  );
}
