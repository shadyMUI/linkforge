// English is the reference: every other language must have the same keys, and
// the compiler checks it. The service and the phone already answer in English,
// so this file needs no list of errors.

export const en = {
  // Shell
  connected: "Connected",
  notConnected: "Not connected",
  noPhone: "No phone",
  connectPhone: "Connect a phone",
  sections: "Sections",
  messages: "Messages",
  calls: "Calls",
  apps: "Apps",
  photos: "Photos",
  files: "Files",
  pro: "Pro Mode",
  settings: "Settings",
  close: "Close",
  cancel: "Cancel",
  retry: "Try again",
  refresh: "Refresh",
  loading: "Loading…",
  skipToContent: "Skip to the content",
  failed: "That did not work",
  serviceDown: "LinkForge is starting again",
  serviceDownBody:
    "The part of LinkForge that runs in the background was closed. It starts again by itself in a few seconds. If it does not, close this window and open LinkForge again.",

  // Connection
  welcomeTitle: "Your phone, on your PC",
  welcomeBody:
    "Read and answer messages, see photos, move files and use the phone screen from here. Everything stays on your own network.",
  waitingTitle: "Waiting for your phone",
  waitingBody:
    "Open LinkForge on the phone: it connects by itself. If it does not, tap “Connect”. Both devices need the same Wi-Fi.",
  pairAnother: "Connect another phone",
  step1: "Install LinkForge on the phone and open it.",
  step2: "Check that phone and PC use the same Wi-Fi.",
  step3: "Show the QR code here and scan it with the phone.",
  showCode: "Show the QR code",
  opening: "Opening…",
  scanTitle: "Scan this code with the phone",
  scanBody: "In LinkForge on the phone, tap “Scan QR code”.",
  scanLeft: (seconds: number) => `The code is valid for ${seconds} more seconds.`,
  qrLabel: "QR code to connect the phone",

  // Phone pane
  openScreen: "Open the phone screen",
  closeScreen: "Close the phone screen",
  waitingForPhone: "Waiting for the phone…",
  screenOpen: "The screen is open in its own window.",
  screenPrompt: "Accept the request on the phone if it appears.",
  back: "Back",
  home: "Home",
  recents: "Recent apps",
  battery: (percent: number) => `Battery ${percent}%`,
  charging: "charging",
  batteryLow: "low",
  wifiOff: "Not on Wi-Fi",
  wifiSignal: (bars: number) =>
    ["Wi-Fi", "Weak Wi-Fi", "Fair Wi-Fi", "Good Wi-Fi", "Very good Wi-Fi"][bars] ?? "Wi-Fi",
  soundMode: "Sound mode",
  soundNormal: "Sound",
  soundVibrate: "Vibrate",
  soundSilent: "Silent",
  dnd: "Do not disturb",
  on: "On",
  off: "Off",
  findPhone: "Ring my phone",
  findPhoneHint: "Rings even when silent",
  stopRinging: "Stop ringing",
  ringing: "Ringing…",
  volume: "Phone volume",
  media: "Playing on the phone",
  play: "Play",
  pause: "Pause",
  next: "Next track",
  previous: "Previous track",
  position: "Position in the track",

  // Card beside the clock
  trayFirst: "LinkForge stays here and keeps the phone connected. Choose “Quit” to close it completely.",
  trayWaiting: "It connects by itself when it is near.",
  openLinkForge: "Open LinkForge",
  quit: "Quit",
  quitHint: "The phone disconnects until you open LinkForge again.",

  // Notifications
  notifications: "Notifications",
  clearAll: "Clear all",
  noNotifications: "Nothing new.",
  noNotificationsHint:
    "To see notifications here, turn on “Notifications” in LinkForge on the phone.",
  reply: "Reply",
  send: "Send",
  sending: "Sending…",
  writeReply: "Write a reply",
  dismiss: "Dismiss",
  mute: "Mute this app",
  muted: (app: string) => `${app} no longer shows notifications on this PC.`,
  undo: "Undo",
  earlier: (count: number) => `Earlier (${count})`,
  moreFor: (app: string) => `More for ${app}`,

  // Messages
  newMessage: "New message",
  noConversations: "No messages yet",
  noConversationsHint:
    "To read your SMS here, allow “SMS messages” in LinkForge on the phone.",
  pickConversation: "Choose a conversation",
  pickConversationHint: "Or write a new message to a contact or a number.",
  noMessages: "No messages in this conversation.",
  writeMessage: "Write a message",
  allConversations: "All conversations",
  unread: (count: number) => `${count} unread`,
  to: "To",
  toPlaceholder: "Name or phone number",
  useNumber: (number: string) => `Use ${number}`,
  noContacts: "No contact found. You can type the whole number.",
  change: "Change",
  smsNote: "Sent as SMS from your phone. Your operator may charge for it.",
  smsParts: (count: number) =>
    count === 1 ? "This message is 1 SMS." : `This long message is sent as ${count} SMS.`,
  messageSent: (who: string) => `Message sent to ${who}.`,

  // Calls
  recentCalls: "Recent calls",
  noCalls: "No calls yet",
  noCallsHint:
    "To see and make calls from here, allow “Phone calls” in LinkForge on the phone.",
  call: "Call",
  callWho: (who: string) => `Call ${who}`,
  messageWho: (who: string) => `Write to ${who}`,
  callSearch: "Call a contact or a number",
  callSound: "The sound stays on the phone.",
  missed: "Missed",
  incoming: "Received",
  outgoing: "Made",
  unknownNumber: "Hidden number",
  incomingCall: "Incoming call",
  callingNow: "Call in progress",
  callEnded: "Call ended",
  answer: "Answer",
  reject: "Reject",
  hangUp: "Hang up",

  // Apps
  searchApps: "Search apps",
  noApps: "No apps found",
  appOpened: (name: string) => `${name} is open on the phone.`,
  openApp: (name: string) => `Open ${name}`,
  ownWindow: "Window",
  openAppWindow: (name: string) => `Open ${name} in its own window`,
  appWindowOpened: (name: string) => `${name} is open in its own window.`,
  appsHint: "An app opens on the phone and shows in the phone screen window.",
  appsHintPro:
    "Pro Mode: each app opens in its own window. Open more than one to use different apps at the same time.",
  openWindows: "Open app windows",
  closeWindow: (name: string) => `Close ${name}`,
  windowOpen: "Open",
  windowsHint:
    "Every window is a live app. They work at the same time; close one here or from its own window.",

  // Photos
  noPhotos: "No photos yet",
  noPhotosHint: "To see your gallery here, allow “Photos” in LinkForge on the phone.",
  loadMore: "Show more photos",
  photo: "Photo",
  openPhoto: (name: string) => `Open ${name}`,
  savePhoto: "Save to Downloads",
  saveAs: "Choose where to save…",
  saving: "Saving…",
  savedTo: (path: string) => `Saved in ${path}`,
  photoLoading: "Loading the photo…",
  photoNoPreview: "This photo has no preview.",
  photoFull: "Full resolution",
  photoFullLoading: "Loading full resolution…",
  zoomIn: "Zoom in",
  zoomOut: "Zoom out",
  zoomReset: "Reset zoom",
  zoomHint:
    "Scroll or use + and − to zoom. Drag to move. Double-click to reset.",
  selectPhoto: (name: string) => `Select ${name}`,
  unselectPhoto: (name: string) => `Deselect ${name}`,
  selectAll: "Select all",
  deselectAll: "Clear selection",
  selectedCount: (count: number) =>
    count === 1 ? "1 photo selected" : `${count} photos selected`,
  saveToFolder: "Choose folder…",
  openFolder: "Open folder",
  photosQueued: (count: number) =>
    count === 1
      ? "1 photo added to Transfers."
      : `${count} photos added to Transfers.`,
  deletePhotoBody: "The photo is removed from the phone. This cannot be undone.",
  deletePhotosTitle: (count: number) =>
    count === 1 ? "Delete this photo?" : `Delete ${count} photos?`,
  deletePhotosBody:
    "The photos are removed from the phone. This cannot be undone.",
  photosDeleted: (count: number) =>
    count === 1
      ? "1 photo deleted from the phone."
      : `${count} photos deleted from the phone.`,

  // Files
  phoneStorage: "Phone storage",
  sendFile: "Send a file here",
  copying: "Copying…",
  emptyFolder: "This folder is empty",
  emptyFolderHint:
    "If you expected files here, allow “Files” in LinkForge on the phone.",
  folder: "Folder",
  moreActions: (name: string) => `Actions for ${name}`,
  saveDownload: "Save to Downloads",
  rename: "Rename",
  newName: "New name",
  delete: "Delete",
  deleteTitle: (name: string) => `Delete “${name}”?`,
  deleteFileBody: "The file is removed from the phone. This cannot be undone.",
  deleteFolderBody: "The folder is removed from the phone. This cannot be undone.",
  renamed: (name: string) => `Renamed to ${name}.`,
  deleted: "Deleted from the phone.",
  fileSent: (path: string) => `Copied to ${path}`,
  path: "Folder path",
  dragHint: "You can also drag files here from the PC.",
  dropFiles: "Drop to send to the phone",
  dropFilesHint: "Files go to the open folder, or to Download.",
  filesMore: (count: number) =>
    `This folder is very large. Only the first ${count} entries are shown.`,
  filesAdded: (count: number) =>
    count === 1 ? "1 file added to Transfers." : `${count} files added to Transfers.`,
  selectFile: (name: string) => `Select ${name}`,
  downloadSelected: (count: number) =>
    count === 1 ? "Save 1 file to Downloads" : `Save ${count} files to Downloads`,
  clearSelection: "Clear selection",

  // Transfers
  transfers: "Transfers",
  transfersClear: "Remove finished",
  transferKindUpload: "To the phone",
  transferKindDownload: "To the PC",
  transferKindPhoto: "Photo to the PC",
  transferProgress: "Transfer progress",
  transferQueued: "Waiting",
  transferRunning: "Copying…",
  transferDone: "Done",
  transferFailed: "Not done",
  transferCancelled: "Cancelled",
  transferAdded: "Added to Transfers.",

  // Settings
  thisPhone: "Connected phone",
  disconnect: "Disconnect",
  disconnectHint: "The phone stays in the list and can connect again.",
  freeSpace: (size: string) => `${size} free on the phone`,
  updatesTitle: "Updates",
  updatesBody:
    "LinkForge checks GitHub for a new release when it starts and every hour.",
  checkUpdates: "Check for updates",
  checkingUpdates: "Checking for updates…",
  upToDate: "You have the newest version.",
  updateAvailable: (version: string) => `Version ${version} is available.`,
  updateNow: "Update now",
  downloadingUpdate: (percent: number) => `Downloading the update… ${percent}%`,
  installingUpdate:
    "Installing the update. LinkForge closes and opens again by itself.",
  updateFailed: "The update did not work. Try again later.",
  clipboardTitle: "Share copied text and images",
  clipboardBody:
    "Text and images you copy on the PC also reach the phone, and the other way round. Content that a password manager marks as secret is never sent.",
  mutedTitle: "Muted apps",
  mutedNone: "No muted apps. You can mute one from its notification.",
  unmute: "Show again",
  unmuteApp: (name: string) => `Show notifications from ${name} again`,
  forgetTitle: "Forget all phones",
  forgetBody: (count: number) =>
    count === 1
      ? "1 phone can connect to this PC."
      : `${count} phones can connect to this PC.`,
  forget: "Forget",
  forgetConfirmTitle: "Forget all phones?",
  forgetConfirmBody:
    "No phone can connect until you scan a new QR code. Nothing is deleted from the phone.",
  shortcuts: "Keyboard shortcuts",
  shortcutSections: "Open a section",
  shortcutScreen: "Open or close the phone screen",
  shortcutFull: "Full screen, in the phone screen window",
  shortcutBack: "Back, in the phone screen window",
  shortcutHome: "Home, in the phone screen window",
  shortcutRecents: "Recent apps, in the phone screen window",
  proGuideTitle: "Pro Mode",
  proGuideBody:
    "Removes the screen-sharing request and opens apps in separate windows. Turn it on from the phone with Shizuku, without a PC, or from the PC over USB.",
  proGuideButton: "Open the Pro Mode guide",
  proIntro:
    "Pro Mode removes the screen-sharing request and opens apps in separate windows. You can turn it on from the phone with Shizuku, without a PC, or from the PC with the phone on USB. After a phone restart, start Shizuku again and tap Activate Pro Mode, or repeat the PC steps.",
  proShizukuTitle: "Phone only (Shizuku)",
  proShizukuSub: "No PC. Shizuku starts Pro Mode from the phone.",
  proShizukuSteps: [
    "Install Shizuku and start it with wireless debugging (Settings → Developer options → Wireless debugging).",
    "Open LinkForge on the phone and tap “Activate Pro Mode”. If Shizuku asks for permission, tap Allow.",
    "Keep Shizuku running. After a phone restart, start Shizuku again and tap “Activate Pro Mode”.",
  ],
  proShizukuTip:
    "Shizuku starts on the phone with wireless debugging, without a PC. If you do not have it, use the PC over USB.",
  proPhoneTitle: "On the phone (USB)",
  proPhoneSub: "Do this once if you use the PC over USB. USB debugging stays on.",
  proPhoneSteps: [
    "Open Settings, go to About phone and tap Build number 7 times. On Xiaomi and HyperOS tap HyperOS version or MIUI version. You should see “You are now a developer”.",
    "Go back, open Developer options and turn on USB debugging.",
    "Connect the phone to the PC with a USB data cable and unlock the screen. If asked “Allow USB debugging?”, tap Allow.",
  ],
  proPhoneTip:
    "Xiaomi / HyperOS: also turn on “USB debugging (Security settings)” and “Install via USB”. If no prompt appears, try another cable or USB port.",
  proPcTitle: "On the PC (USB)",
  proPcSub: "Repeat this after every phone restart.",
  proPcSteps: [
    "Install LinkForge on the PC and download linkforge-shell.dex from the releases page. Put it in the Downloads folder.",
    "Quit LinkForge from the icon beside the clock (Quit). Close other programs that use the phone over USB, such as Android Studio or an ADB server.",
    "Open PowerShell in the Downloads folder (right click → Open in Terminal) and run these commands:",
    "Wait for “The shell server is running as UID 2000”. If the phone asks for permission, tap Allow. Then open LinkForge and connect the phone.",
  ],
  proPcSource: "Have the source code? Run this in the project folder:",
  proCheckTitle: "How to check that it is on",
  proChecks: [
    "Opening the phone screen from the PC no longer asks to share the screen.",
    "In Apps, each app also has a button to open it in its own window.",
    "The Pro Mode card on the phone says “Pro Mode is on”.",
  ],
  proFaqTitle: "Common problems",
  proFaq: [
    {
      q: "The command stops and does not finish",
      a: "Check the phone screen: there may be an “Allow USB debugging?” prompt to accept. If not, unplug and plug the USB cable again.",
    },
    {
      q: "It says “failed to open device (error 5)”",
      a: "Another program is using the phone over USB. Quit LinkForge, Android Studio and other ADB tools, run adb kill-server and try again.",
    },
    {
      q: "After a phone restart Pro Mode is gone",
      a: "This is normal. With Shizuku, start it again and tap “Activate Pro Mode”. Without it, repeat only the PC steps. The phone settings stay on.",
    },
    {
      q: "Can I turn it on from the phone alone?",
      a: "Yes, with Shizuku: start it on the phone with wireless debugging, then tap “Activate Pro Mode” in LinkForge. Without Shizuku you need the PC over USB.",
    },
  ],
  technical: "Technical details",
  technicalHint: "Useful when something does not connect.",
  pcName: "PC name",
  address: "Address",
  pcKey: "PC key",
  phoneKey: "Phone key",
  version: "Version",
  mode: "Mode",
  response: "Response time",
  test: "Test",
  connectedFor: "Connected for",
  privacy: "No account and no cloud: phone and PC talk only on your network.",

  now: "now",

  language: "Language",
  languageBody: "LinkForge follows the language of your computer, unless you choose one here.",
  languageAuto: "Automatic",
};

export type Texts = typeof en;
