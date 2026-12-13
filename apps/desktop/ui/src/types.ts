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

export type Snapshot = {
  device: DeviceView;
  pins: number;
  pairing: PairingView | null;
  session: SessionView | null;
  mirror: MirrorView | null;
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
};
