import { invoke } from "@tauri-apps/api/core";
import type { Snapshot } from "./types";

/** True inside the Tauri webview; false in a plain browser tab. */
export function isDesktop(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function getSnapshot(): Promise<Snapshot> {
  return invoke<Snapshot>("get_snapshot");
}

export function startPairing(): Promise<Snapshot> {
  return invoke<Snapshot>("start_pairing");
}

export function cancelPairing(): Promise<Snapshot> {
  return invoke<Snapshot>("cancel_pairing");
}

export function disconnect(): Promise<Snapshot> {
  return invoke<Snapshot>("disconnect");
}

export function startMirror(): Promise<Snapshot> {
  return invoke<Snapshot>("start_mirror");
}

export function stopMirror(): Promise<Snapshot> {
  return invoke<Snapshot>("stop_mirror");
}

export function requestConversations(): Promise<Snapshot> {
  return invoke<Snapshot>("request_conversations");
}

export function closeThread(): Promise<Snapshot> {
  return invoke<Snapshot>("close_thread");
}

export function openThread(threadId: number): Promise<Snapshot> {
  return invoke<Snapshot>("open_thread", { threadId });
}

export function sendSms(
  threadId: number,
  recipients: string[],
  body: string,
): Promise<Snapshot> {
  return invoke<Snapshot>("send_sms", { threadId, recipients, body });
}

export function fetchPhotos(pageToken: string): Promise<Snapshot> {
  return invoke<Snapshot>("fetch_photos", { pageToken });
}

export function fetchThumbnail(
  mediaId: number,
  maxDim = 320,
): Promise<number[]> {
  return invoke<number[]>("fetch_thumbnail", { mediaId, maxDim });
}

export function savePhoto(
  mediaId: number,
  name: string,
  saveTo: string,
): Promise<string> {
  return invoke<string>("save_photo", { mediaId, name, saveTo });
}

export function listFiles(path: string): Promise<Snapshot> {
  return invoke<Snapshot>("list_files", { path });
}

export function downloadFile(path: string, saveTo: string): Promise<string> {
  return invoke<string>("download_file", { path, saveTo });
}

export function saveFile(name: string): Promise<string | null> {
  return invoke<string | null>("save_file", { name });
}

export function renameFile(path: string, newName: string): Promise<Snapshot> {
  return invoke<Snapshot>("rename_file", { path, newName });
}

export function deleteFile(path: string): Promise<Snapshot> {
  return invoke<Snapshot>("delete_file", { path });
}

export function uploadFile(
  localPath: string,
  targetDir: string,
): Promise<string> {
  return invoke<string>("upload_file", { localPath, targetDir });
}

export function pickFile(): Promise<string | null> {
  return invoke<string | null>("pick_file");
}

export function ping(): Promise<number> {
  return invoke<number>("ping");
}

export function dismissNotification(key: string): Promise<Snapshot> {
  return invoke<Snapshot>("dismiss_notification", { key });
}

export function replyNotification(
  key: string,
  actionIndex: number,
  text: string,
): Promise<Snapshot> {
  return invoke<Snapshot>("reply_notification", { key, actionIndex, text });
}
