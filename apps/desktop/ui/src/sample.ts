// Sample data for `npm run dev` in a normal browser. The shipped app never
// loads this file. `?state=idle`, `?state=waiting` and `?state=pairing` show
// the screens without a phone; `?call=1` shows an incoming call.

import type { Snapshot, UpdateStatus } from "./types";

const now = Date.now();
const query = new URLSearchParams(location.search);
const minutes = (count: number) => now - count * 60_000;

const snapshot: Snapshot = {
  device: {
    id: "a1b2c3",
    name: "PC di prova",
    fingerprint: "00112233445566778899aabbccddeeff",
    port: 47821,
    version: "0.1.0",
    lanAddress: "192.0.2.10",
  },
  pins: 1,
  pairing: null,
  session: {
    peerName: "Telefono di prova",
    peerId: "phone",
    peerFingerprint: "ffeeddccbbaa99887766554433221100",
    sessionId: "session",
    rttMs: 6,
    connectedSecs: 754,
    tier: "base",
  },
  mirror: null,
  windows: [],
  notifications: [
    { key: "1", app: "Chat", package: "example.chat", title: "Giulia", text: "Ci vediamo alle 18 davanti alla stazione?", postedAtUnixMs: minutes(2), ongoing: false, replyActionIndex: 0 },
    { key: "2", app: "Calendario", package: "example.calendar", title: "Dentista", text: "Domani alle 9:30", postedAtUnixMs: minutes(48), ongoing: false, replyActionIndex: -1 },
    { key: "3", app: "Mappe", package: "example.maps", title: "Navigazione attiva", text: "", postedAtUnixMs: minutes(5), ongoing: true, replyActionIndex: -1 },
  ],
  history: [
    { key: "4", app: "Meteo", package: "example.weather", title: "Pioggia in arrivo", text: "Dalle 15 alle 17", postedAtUnixMs: minutes(300), ongoing: false, replyActionIndex: -1 },
  ],
  conversations: [
    { threadId: 1, address: "+390000000001", displayName: "Giulia Rossi", snippet: "Perfetto, a dopo!", lastMessageUnixMs: minutes(12), unreadCount: 2 },
    { threadId: 2, address: "+390000000002", displayName: "", snippet: "Il tuo pacco arriva oggi tra le 14 e le 16.", lastMessageUnixMs: minutes(190), unreadCount: 0 },
    { threadId: 3, address: "+390000000003", displayName: "Marco", snippet: "Ti chiamo stasera", lastMessageUnixMs: minutes(3000), unreadCount: 0 },
  ],
  threadId: null,
  messages: [],
  smsError: null,
  photos: [],
  photosNext: null,
  filesPath: "",
  files: [],
  filesWritable: true,
  filesError: null,
  filesMore: false,
  transfers: [],
  status: { batteryPercent: 68, charging: false, batteryLow: false, wifi: "Wi-Fi", wifiBars: 4, operator: "", ringer: "vibrate", dnd: false, volume: 6, volumeMax: 15, storageFreeBytes: 41_000_000_000, wallpaper: query.get("wallpaper") ?? "" },
  media: { title: "Brano di prova", artist: "Artista", durationMs: 214_000, positionMs: 63_000, receivedAtUnixMs: now, playing: true },
  call: null,
  finding: false,
  settings: { clipboard: true, mutedApps: [] },
};

if (query.get("pro")) snapshot.session!.tier = "pro";
const state = query.get("state");
if (state) {
  snapshot.session = null;
  snapshot.pins = state === "waiting" ? 1 : 0;
}
if (state === "pairing") {
  snapshot.pairing = {
    expiresInSecs: 94,
    qr: { size: 25, cells: Array.from({ length: 625 }, (_, i) => (i * 7919) % 13 < 6) },
  };
}
if (query.get("call")) {
  snapshot.call = { id: "c", state: "ringing", incoming: true, number: "+390000000003", name: "Marco", changedAtUnixMs: now };
}

const names = ["Banca", "Calcolatrice", "Calendario", "Chat", "Contatti", "Fotocamera", "Galleria", "Mappe", "Meteo", "Musica", "Note", "Orologio", "Posta", "Salute"];

async function picture(id: number): Promise<ArrayBuffer> {
  const canvas = document.createElement("canvas");
  canvas.width = 320;
  canvas.height = 320;
  const context = canvas.getContext("2d")!;
  context.fillStyle = `hsl(${(id * 47) % 360} 45% 55%)`;
  context.fillRect(0, 0, 320, 320);
  context.fillStyle = `hsl(${(id * 47 + 30) % 360} 50% 35%)`;
  context.beginPath();
  context.arc(160, 340, 190, 0, 7);
  context.fill();
  const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/webp"));
  return blob!.arrayBuffer();
}

/** A landscape with a sun, as base64 WebP. */
async function scene(light: number): Promise<string> {
  const canvas = document.createElement("canvas");
  canvas.width = 630;
  canvas.height = 1400;
  const context = canvas.getContext("2d")!;
  const sky = context.createLinearGradient(0, 0, 0, 1400);
  sky.addColorStop(0, `hsl(215 60% ${light}%)`);
  sky.addColorStop(1, `hsl(25 80% ${light}%)`);
  context.fillStyle = sky;
  context.fillRect(0, 0, 630, 1400);
  context.fillStyle = "#fff3c4";
  context.beginPath();
  context.arc(420, 820, 90, 0, 7);
  context.fill();
  return canvas.toDataURL("image/webp").split(",")[1];
}

let updatePhase: UpdateStatus["phase"] = query.get("update") === "error" ? "error" : query.get("update") ? "available" : "uptodate";
function updateSample(): UpdateStatus {
  if (updatePhase === "downloading") {
    updatePhase = "installing";
  }
  return {
    phase: updatePhase,
    current: "0.1.8",
    version: "0.1.9",
    notes: "",
    progress: updatePhase === "installing" ? 5_900_000 : 0,
    total: 5_900_000,
    error: updatePhase === "error" ? "The download stopped: connection closed" : null,
    checkedAtUnix: Math.floor(now / 1000),
  };
}

export async function sampleInvoke(
  command: string,
  args: Record<string, unknown> = {},
): Promise<unknown> {
  await new Promise((done) => setTimeout(done, 120));
  const status = snapshot.status!;
  switch (command) {
    case "list_apps":
      return names.map((label) => ({ package: label, label, icon: "" }));
    case "call_log":
      return [
        { id: "1", number: "+390000000003", name: "Marco", incoming: true, missed: true, startedAtUnixMs: minutes(20), durationSecs: 0 },
        { id: "2", number: "+390000000001", name: "Giulia Rossi", incoming: false, missed: false, startedAtUnixMs: minutes(90), durationSecs: 187 },
        { id: "3", number: "", name: "", incoming: true, missed: false, startedAtUnixMs: minutes(2000), durationSecs: 22 },
      ];
    case "search_contacts":
      return [
        { name: "Giulia Rossi", number: "+390000000001", label: "Cellulare" },
        { name: "Marco", number: "+390000000003", label: "Casa" },
      ].filter((item) => item.name.toLowerCase().includes(String(args.query).toLowerCase()));
    case "wallpapers":
      return { home: await scene(query.get("wallpaper") === "bright" ? 92 : 45), lock: await scene(60) };
    case "fetch_thumbnail":
    case "fetch_photo_full":
      return picture(Number(args.mediaId));
    case "delete_photo":
      snapshot.photos = snapshot.photos.filter(
        (photo) => photo.mediaId !== Number(args.mediaId),
      );
      break;
    case "pick_file":
      return "C:\\\\Users\\\\prova\\\\documento.pdf";
    case "pick_files":
      return ["C:\\\\Users\\\\prova\\\\documento.pdf", "C:\\\\Users\\\\prova\\\\foto.jpg"];
    case "pick_folder":
      return "Downloads\\\\Foto";
    case "show_in_folder":
      return null;
    case "fetch_photos":
      snapshot.photos = Array.from({ length: 22 }, (_, index) => ({
        mediaId: index + 1, displayName: `IMG_${index + 1}.jpg`, mime: "image/webp", width: 4000, height: 3000, sizeBytes: 3_400_000, dateTakenUnixMs: minutes(index * 700), bucketName: "Camera",
      }));
      snapshot.photosNext = "more";
      break;
    case "list_files":
      snapshot.filesPath = String(args.path || "/storage/emulated/0");
      snapshot.files = ["Documents", "Download", "Music"].map((name) => ({ path: `${snapshot.filesPath}/${name}`, name, isDir: true, sizeBytes: 0, mtimeUnixMs: minutes(9000), hidden: false }));
      snapshot.files.push({ path: `${snapshot.filesPath}/appunti.pdf`, name: "appunti.pdf", isDir: false, sizeBytes: 482_000, mtimeUnixMs: minutes(400), hidden: false });
      break;
    case "open_thread":
      snapshot.threadId = Number(args.threadId);
      snapshot.messages = [
        { messageId: 1, threadId: 1, address: "+390000000001", incoming: true, body: "Ciao! Passi tu a prendere il pane?", timestampUnixMs: minutes(30) },
        { messageId: 2, threadId: 1, address: "+390000000001", incoming: false, body: "Sì, esco tra poco.", timestampUnixMs: minutes(20) },
        { messageId: 3, threadId: 1, address: "+390000000001", incoming: true, body: "Perfetto, a dopo!", timestampUnixMs: minutes(12) },
      ];
      break;
    case "close_thread":
      snapshot.threadId = null;
      break;
    case "start_mirror":
      snapshot.mirror = { sessionId: "m" };
      break;
    case "start_app_window": {
      const packageName = String(args.package);
      if (!snapshot.windows.some((item) => item.package === packageName)) {
        snapshot.windows.push({
          package: packageName,
          label: String(args.label || packageName),
          sessionId: `w${snapshot.windows.length + 1}`,
        });
      }
      break;
    }
    case "close_app_window":
      snapshot.windows = snapshot.windows.filter((item) => item.package !== String(args.package));
      break;
    case "stop_mirror":
      snapshot.mirror = null;
      break;
    case "quick_control": {
      const action = String(args.action);
      if (action.startsWith("dnd")) status.dnd = action === "dnd_on";
      if (action.startsWith("ringer_")) status.ringer = action.slice(7) as typeof status.ringer;
      if (action === "volume") status.volume = Number(args.volume);
      if (action.startsWith("ring_")) snapshot.finding = action === "ring_start";
      break;
    }
    case "set_clipboard":
      snapshot.settings.clipboard = Boolean(args.enabled);
      break;
    case "upload_file":
    case "download_file":
    case "save_photo": {
      const source = command === "upload_file" ? String(args.localPath) : command === "save_photo" ? (String(args.name || "") || "IMG_1.jpg") : String(args.path ?? "IMG_1.jpg");
      const name = source.split(/[\\/]/).pop() || "file";
      const id = `s${Date.now()}`;
      const detail = command === "upload_file" ? String(args.targetDir || "") : String(args.saveTo || "") || "Downloads\\LinkForge";
      snapshot.transfers.push({
        id,
        kind: command === "upload_file" ? "upload" : command === "save_photo" ? "photo" : "download",
        name,
        detail,
        totalBytes: 1000,
        doneBytes: 0,
        state: "running",
        error: "",
        result: "",
        addedAtUnixMs: Date.now(),
      });
      setTimeout(() => {
        const item = snapshot.transfers.find((entry) => entry.id === id);
        if (item && item.state === "running") {
          item.doneBytes = 1000;
          item.state = "done";
          item.result = command === "upload_file" ? `${item.detail}/${item.name}` : `${item.detail}\\${item.name}`;
        }
      }, 1500);
      break;
    }
    case "cancel_transfer":
      snapshot.transfers = snapshot.transfers.map((item) =>
        item.id === args.id && (item.state === "queued" || item.state === "running")
          ? { ...item, state: "cancelled" }
          : item,
      );
      break;
    case "retry_transfer":
      snapshot.transfers = snapshot.transfers.map((item) =>
        item.id === args.id
          ? { ...item, state: "queued", doneBytes: 0, error: "" }
          : item,
      );
      break;
    case "clear_transfers":
      snapshot.transfers = snapshot.transfers.filter(
        (item) => item.state === "queued" || item.state === "running",
      );
      break;
    case "dial":
      throw new Error("Allow phone calls for LinkForge on the phone, then try again.");
    case "update_status":
      return updateSample();
    case "check_update":
      if (updatePhase === "downloading" || updatePhase === "installing") updatePhase = "available";
      return updateSample();
    case "install_update":
      updatePhase = "installing";
      return updateSample();
  }
  return structuredClone(snapshot);
}
