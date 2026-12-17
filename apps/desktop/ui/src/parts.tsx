// Small pieces shared by every section: icons, dialog, empty state, formats.

import { useEffect, useRef, type ReactNode } from "react";
import { locale, t } from "./i18n";

/** Outline icons on a 24 px grid, drawn for LinkForge. */
const paths = {
  messages: "M4 6.5A2.5 2.5 0 0 1 6.5 4h11A2.5 2.5 0 0 1 20 6.5v7a2.5 2.5 0 0 1-2.5 2.5H11l-4.5 4v-4A2.5 2.5 0 0 1 4 13.5zM8 8.5h8M8 11.5h5",
  calls: "M6.2 3.8 8.6 3l2 4.6-1.9 1.6a13 13 0 0 0 6.1 6.1l1.6-1.9 4.6 2-.8 2.4a2.6 2.6 0 0 1-2.6 1.8A16 16 0 0 1 4.4 6.4a2.6 2.6 0 0 1 1.8-2.6z",
  hangUp: "M3.2 13.6c5-4.6 12.600-4.600 17.600 0l-1.800 2.900-4-1.300v-2.700a12 12 0 0 0-6 0v2.700l-4 1.300z",
  apps: "M5 4h4.500v5.500H4V5a1 1 0 0 1 1-1zM14.500 4H19a1 1 0 0 1 1 1v4.500h-5.500zM4 14.500h5.500V20H5a1 1 0 0 1-1-1zM14.500 14.500H20V19a1 1 0 0 1-1 1h-4.500z",
  photos: "M4 6.500A2.500 2.500 0 0 1 6.500 4h11A2.500 2.500 0 0 1 20 6.500v11a2.500 2.500 0 0 1-2.500 2.500h-11A2.500 2.500 0 0 1 4 17.500zM4.500 17l4.700-4.700 3.300 3.300 2.500-2.500 4.500 4.500M15.500 8.500v.01",
  files: "M3.500 7A2 2 0 0 1 5.500 5h3.800l2.200 2.500h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z",
  file: "M7 3.500h6.500L18 8v11a1.500 1.500 0 0 1-1.500 1.500h-9.500A1.500 1.500 0 0 1 5.500 19V5A1.500 1.500 0 0 1 7 3.500zM13 3.500V8.500h5",
  settings: "M4 7h9M17 7h3M4 17h3M11 17h9M15 9.200a2.200 2.200 0 1 0 0-4.400 2.200 2.200 0 0 0 0 4.400zM9 19.200a2.200 2.200 0 1 0 0-4.400 2.200 2.200 0 0 0 0 4.400z",
  screen: "M8 3h8a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM10.500 18h3",
  back: "M14.500 5.500 8 12l6.500 6.500",
  home: "M12 4.500 4.500 11v8.500h15V11z",
  recents: "M8 8h11.500v11.500H8zM4.500 16V4.500H16",
  moon: "M19.500 14.200A8 8 0 0 1 9.800 4.500a8 8 0 1 0 9.700 9.700z",
  sound: "M6 16.500V11a6 6 0 0 1 12 0v5.500l1.500 1.500h-15zM10 20.500h4",
  vibrate: "M9 4.500h6a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1v-13a1 1 0 0 1 1-1zM4.500 9v6M19.500 9v6",
  silent: "M6 16.500V11a6 6 0 0 1 9.700-4.700M18 10.500v6l1.500 1.500H8M10 20.500h4M4 4l16 16",
  find: "M12 14.500a2.500 2.500 0 1 0 0-5 2.500 2.500 0 0 0 0 5zM7.500 16.500a6.400 6.400 0 0 1 0-9M16.500 7.500a6.400 6.400 0 0 1 0 9M4.700 19.300a10.300 10.300 0 0 1 0-14.600M19.300 4.700a10.300 10.300 0 0 1 0 14.600",
  volume: "M4.500 9.500H8L12.500 5.500v13L8 14.500H4.500zM15.500 9a4.200 4.200 0 0 1 0 6M18 6.500a7.800 7.800 0 0 1 0 11",
  play: "M8 5.500v13l10.500-6.500z",
  pause: "M8.500 5.500v13M15.500 5.500v13",
  next: "M6 5.500v13l9.500-6.500zM18 5.500v13",
  previous: "M18 5.500v13L8.500 12zM6 5.500v13",
  more: "M6 12v.01M12 12v.01M18 12v.01",
  close: "M6.500 6.500l11 11M17.500 6.500l-11 11",
  refresh: "M19.500 12a7.500 7.500 0 1 1-2.300-5.400M19.500 4v4h-4",
  plus: "M12 5v14M5 12h14",
  minus: "M5 12h14",
  search: "M10.500 17a6.500 6.500 0 1 0 0-13 6.500 6.500 0 0 0 0 13zM15.500 15.500 20 20",
  save: "M12 4v11M7.500 11l4.500 4.500L16.500 11M5 19.500h14",
  upload: "M12 15.500V4.500M7.500 9 12 4.500 16.500 9M5 19.500h14",
  edit: "M5 19l1-4L15.500 5.500l3 3L9 18z",
  trash: "M5 7h14M9.500 7V4.500h5V7M7 7l.8 12.500h8.400L17 7M10.300 10.500v5.500M13.700 10.500v5.500",
  incoming: "M18 6 7 17M7 9v8h8",
  outgoing: "M6 18 17 7M9 7h8v8",
  missed: "M5 7l6 6 7-7M5 12V7h5M18 18H8",
  wifi: "M3.500 9.500a12.500 12.500 0 0 1 17 0M6.700 13a8 8 0 0 1 10.600 0M9.700 16.300a3.600 3.600 0 0 1 4.600 0M12 19.200v.01",
  chevron: "M9.500 6l6 6-6 6",
  warning: "M12 4 3 19.500h18zM12 10v4.500M12 17v.01",
  check: "M5 12.500l4.500 4.500L19 7.500",
  window: "M4 5.500h16v13H4zM4 9.500h16M7 7.500h.01M9.500 7.500h.01",
} as const;

export type IconName = keyof typeof paths;

export function Icon({ name, size = 20 }: { name: IconName; size?: number }) {
  return (
    <svg
      className="icon"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={name === "more" ? 2.8 : 1.7}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={paths[name]} />
    </svg>
  );
}

/** A modal on the native `dialog` element: focus and Escape work by default. */
export function Dialog({
  title,
  onClose,
  wide = false,
  children,
}: {
  title: string;
  onClose: () => void;
  wide?: boolean;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const element = ref.current;
    if (element && !element.open) {
      element.showModal();
    }
  }, []);
  return (
    <dialog
      ref={ref}
      className={wide ? "dialog wide" : "dialog"}
      aria-label={title}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClick={(event) => {
        if (event.target === ref.current) onClose();
      }}
    >
      <div className="dialog-body">
        <header className="dialog-head">
          <h2>{title}</h2>
          <button className="icon-button" onClick={onClose} aria-label={t.close}>
            <Icon name="close" />
          </button>
        </header>
        {children}
      </div>
    </dialog>
  );
}

export function Empty({
  icon,
  title,
  hint,
  children,
}: {
  icon: IconName;
  title: string;
  hint?: string;
  children?: ReactNode;
}) {
  return (
    <div className="empty">
      <Icon name={icon} size={40} />
      <h3>{title}</h3>
      {hint && <p>{hint}</p>}
      {children}
    </div>
  );
}

export function SectionHead({
  title,
  children,
}: {
  title: string;
  children?: ReactNode;
}) {
  return (
    <header className="section-head">
      <h1>{title}</h1>
      <div className="section-actions">{children}</div>
    </header>
  );
}

/** First letters on a quiet circle; a person icon is not needed. */
export function Avatar({ name }: { name: string }) {
  const letters = name
    .split(/\s+/)
    .filter((word) => /^\p{L}/u.test(word))
    .slice(0, 2)
    .map((word) => word[0]!.toUpperCase())
    .join("");
  return (
    <span className="avatar" aria-hidden="true">
      {letters || "#"}
    </span>
  );
}

export function date(unixMs: number): string {
  if (!unixMs) return "";
  return new Date(unixMs).toLocaleDateString(locale, {
    day: "numeric",
    month: "short",
    year: "numeric",
  });
}

export function bytes(value: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let index = 0;
  let size = value;
  while (size >= 1024 && index < units.length - 1) {
    size /= 1024;
    index += 1;
  }
  return `${size.toLocaleString(locale, {
    maximumFractionDigits: index > 1 ? 1 : 0,
  })} ${units[index]}`;
}

const relative = new Intl.RelativeTimeFormat(locale, {
  numeric: "auto",
  style: "short",
});

export function ago(unixMs: number): string {
  const minutes = Math.floor((Date.now() - unixMs) / 60_000);
  if (minutes < 1) return t.now;
  if (minutes < 60) return relative.format(-minutes, "minute");
  if (minutes < 24 * 60) return relative.format(-Math.floor(minutes / 60), "hour");
  const days = Math.floor(minutes / (24 * 60));
  return days < 7 ? relative.format(-days, "day") : date(unixMs);
}

/** `3:07`, or `1:02:09` after an hour. */
export function clock(totalSeconds: number): string {
  const seconds = Math.max(0, Math.floor(totalSeconds));
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const pad = (value: number) => String(value).padStart(2, "0");
  return hours > 0
    ? `${hours}:${pad(minutes)}:${pad(seconds % 60)}`
    : `${minutes}:${pad(seconds % 60)}`;
}
