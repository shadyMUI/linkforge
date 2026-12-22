import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import type {
  AppView,
  CallLogView,
  ContactView,
  Snapshot,
  UpdateStatus,
} from "./types";

/** Calls the desktop shell. `npm run dev` in a browser uses sample data. */
async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  if (import.meta.env.DEV && !isDesktop()) {
    const { sampleInvoke } = await import("./sample");
    return sampleInvoke(command, args) as T;
  }
  return tauriInvoke<T>(command, args);
}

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

export function startAppWindow(packageName: string, label: string): Promise<Snapshot> {
  return invoke<Snapshot>("start_app_window", { package: packageName, label });
}

export function stopMirror(): Promise<Snapshot> {
  return invoke<Snapshot>("stop_mirror");
}

/** Close one app window; other app windows stay open. */
export function closeAppWindow(packageName: string): Promise<Snapshot> {
  return invoke<Snapshot>("close_app_window", { package: packageName });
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
): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("fetch_thumbnail", { mediaId, maxDim });
}

export function fetchPhotoFull(mediaId: number): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("fetch_photo_full", { mediaId });
}

export function deletePhoto(mediaId: number): Promise<Snapshot> {
  return invoke<Snapshot>("delete_photo", { mediaId });
}

export function savePhoto(
  mediaId: number,
  name: string,
  saveTo: string,
): Promise<Snapshot> {
  return invoke<Snapshot>("save_photo", { mediaId, name, saveTo });
}

export function listFiles(path: string): Promise<Snapshot> {
  return invoke<Snapshot>("list_files", { path });
}

export function downloadFile(path: string, saveTo: string): Promise<Snapshot> {
  return invoke<Snapshot>("download_file", { path, saveTo });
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
): Promise<Snapshot> {
  return invoke<Snapshot>("upload_file", { localPath, targetDir });
}

export function cancelTransfer(id: string): Promise<Snapshot> {
  return invoke<Snapshot>("cancel_transfer", { id });
}

export function retryTransfer(id: string): Promise<Snapshot> {
  return invoke<Snapshot>("retry_transfer", { id });
}

export function clearTransfers(): Promise<Snapshot> {
  return invoke<Snapshot>("clear_transfers");
}

export function pickFile(): Promise<string | null> {
  return invoke<string | null>("pick_file");
}

export function pickFiles(): Promise<string[]> {
  return invoke<string[]>("pick_files");
}

export function pickFolder(): Promise<string | null> {
  return invoke<string | null>("pick_folder");
}

export function showInFolder(path: string): Promise<void> {
  return invoke<void>("show_in_folder", { path });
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

export function sendNewSms(number: string, body: string): Promise<Snapshot> {
  return invoke<Snapshot>("send_new_sms", { number, body });
}

export function clearNotifications(): Promise<Snapshot> {
  return invoke<Snapshot>("clear_notifications");
}

export function muteApp(
  packageName: string,
  name: string,
  muted: boolean,
): Promise<Snapshot> {
  return invoke<Snapshot>("mute_app", { package: packageName, name, muted });
}

export type QuickAction =
  | "dnd_on"
  | "dnd_off"
  | "ringer_silent"
  | "ringer_vibrate"
  | "ringer_normal"
  | "ring_start"
  | "ring_stop"
  | "volume";

export function quickControl(
  action: QuickAction,
  volume = 0,
): Promise<Snapshot> {
  return invoke<Snapshot>("quick_control", { action, volume });
}

export function mediaControl(
  action: "play" | "pause" | "next" | "previous" | "seek",
  positionMs = 0,
): Promise<Snapshot> {
  return invoke<Snapshot>("media_control", { action, positionMs });
}

export function listApps(): Promise<AppView[]> {
  return invoke<AppView[]>("list_apps");
}

export function launchApp(packageName: string): Promise<Snapshot> {
  return invoke<Snapshot>("launch_app", { package: packageName });
}

export function callLog(): Promise<CallLogView[]> {
  return invoke<CallLogView[]>("call_log");
}

export function dial(number: string): Promise<Snapshot> {
  return invoke<Snapshot>("dial", { number });
}

export function callAction(
  action: "answer" | "reject" | "hang_up",
): Promise<Snapshot> {
  return invoke<Snapshot>("call_action", { action });
}

export function searchContacts(query: string): Promise<ContactView[]> {
  return invoke<ContactView[]>("search_contacts", { query });
}

/** Base64 WebP; `lock` is empty when it is the same as `home`. */
export function wallpapers(): Promise<{ home: string; lock: string }> {
  return invoke<{ home: string; lock: string }>("wallpapers");
}

export function phoneKey(key: "back" | "home" | "recents"): Promise<Snapshot> {
  return invoke<Snapshot>("phone_key", { key });
}

/** An empty code follows the language of the computer. */
export function setLanguage(language: string): Promise<Snapshot> {
  return invoke<Snapshot>("set_language", { language });
}

export function setClipboard(enabled: boolean): Promise<Snapshot> {
  return invoke<Snapshot>("set_clipboard", { enabled });
}

export function forgetPhones(): Promise<Snapshot> {
  return invoke<Snapshot>("forget_phones");
}

/** Give the card beside the clock the height of its content. */
export function fitCard(height: number): Promise<void> {
  return invoke<void>("fit_card", { height });
}

export function closeCard(): Promise<void> {
  return invoke<void>("close_card");
}

/** Open the LinkForge window, or bring it to the front. */
export function openWindow(): Promise<void> {
  return invoke<void>("open_window");
}

/** End LinkForge on this PC, also the part that keeps the phone connected. */
export function quit(): Promise<void> {
  return invoke<void>("quit");
}

/** Last known update state; the shell checks GitHub by itself. */
export function updateStatus(): Promise<UpdateStatus> {
  return invoke<UpdateStatus>("update_status");
}

/** Ask GitHub for a newer release now. */
export function checkUpdate(): Promise<UpdateStatus> {
  return invoke<UpdateStatus>("check_update");
}

/** Download, install and restart LinkForge. */
export function installUpdate(): Promise<UpdateStatus> {
  return invoke<UpdateStatus>("install_update");
}
