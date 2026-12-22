export type QrMatrix = {
  size: number;
  cells: boolean[];
};

export type PairingView = {
  qr: QrMatrix;
  expiresInSecs: number;
};

export type SessionView = {
  peerName: string;
  peerId: string;
  peerFingerprint: string;
  sessionId: string;
  rttMs: number;
  connectedSecs: number;
  tier: string;
};

export type NotificationView = {
  key: string;
  app: string;
  package: string;
  title: string;
  text: string;
  postedAtUnixMs: number;
  ongoing: boolean;
  replyActionIndex: number;
};

export type ConversationView = {
  threadId: number;
  address: string;
  displayName: string;
  snippet: string;
  lastMessageUnixMs: number;
  unreadCount: number;
};

export type SmsView = {
  messageId: number;
  threadId: number;
  address: string;
  incoming: boolean;
  body: string;
  timestampUnixMs: number;
};

export type PhotoView = {
  mediaId: number;
  displayName: string;
  mime: string;
  width: number;
  height: number;
  sizeBytes: number;
  dateTakenUnixMs: number;
  bucketName: string;
};

export type FileView = {
  path: string;
  name: string;
  isDir: boolean;
  sizeBytes: number;
  mtimeUnixMs: number;
  hidden: boolean;
};

export type TransferState = "queued" | "running" | "done" | "failed" | "cancelled";

export type TransferView = {
  id: string;
  kind: "upload" | "download" | "photo";
  name: string;
  detail: string;
  totalBytes: number;
  doneBytes: number;
  state: TransferState;
  error: string;
  result: string;
  addedAtUnixMs: number;
};

export type DeviceView = {
  id: string;
  name: string;
  fingerprint: string;
  port: number;
  version: string;
  lanAddress: string | null;
};

export type MirrorView = {
  sessionId: string;
};

export type WindowView = {
  package: string;
  label: string;
  sessionId: string;
};

export type UpdateStatus = {
  phase:
    | "idle"
    | "checking"
    | "available"
    | "downloading"
    | "installing"
    | "uptodate"
    | "error";
  current: string;
  version: string | null;
  notes: string;
  progress: number;
  total: number;
  error: string | null;
  checkedAtUnix?: number | null;
};

export type Snapshot = {
  device: DeviceView;
  pins: number;
  pairing: PairingView | null;
  session: SessionView | null;
  mirror: MirrorView | null;
  windows: WindowView[];
  notifications: NotificationView[];
  history: NotificationView[];
  conversations: ConversationView[];
  threadId: number | null;
  messages: SmsView[];
  smsError: string | null;
  photos: PhotoView[];
  photosNext: string | null;
  filesPath: string;
  files: FileView[];
  filesWritable: boolean;
  filesError: string | null;
  /** The phone left entries out because the folder is too large. */
  filesMore: boolean;
  transfers: TransferView[];
  status: StatusView | null;
  media: MediaView | null;
  call: CallView | null;
  finding: boolean;
  settings: SettingsView;
};

export type StatusView = {
  batteryPercent: number;
  charging: boolean;
  batteryLow: boolean;
  wifi: string;
  wifiBars: number;
  operator: string;
  ringer: "silent" | "vibrate" | "normal";
  dnd: boolean;
  volume: number;
  volumeMax: number;
  storageFreeBytes: number;
  /** Changes with each new wallpaper; empty when the phone cannot read it. */
  wallpaper: string;
};

export type MediaView = {
  title: string;
  artist: string;
  durationMs: number;
  positionMs: number;
  receivedAtUnixMs: number;
  playing: boolean;
};

export type CallView = {
  id: string;
  state: "ringing" | "active" | "ended";
  incoming: boolean;
  number: string;
  name: string;
  changedAtUnixMs: number;
};

export type AppView = {
  package: string;
  label: string;
  /** Base64 WebP; may be empty. */
  icon: string;
};

export type CallLogView = {
  id: string;
  number: string;
  name: string;
  incoming: boolean;
  missed: boolean;
  startedAtUnixMs: number;
  durationSecs: number;
};

export type ContactView = { name: string; number: string; label: string };

export type SettingsView = {
  clipboard: boolean;
  mutedApps: { package: string; name: string }[];
};
