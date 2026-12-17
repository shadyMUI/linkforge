import {
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import {
  deletePhoto,
  fetchPhotoFull,
  fetchPhotos,
  fetchThumbnail,
  pickFolder,
  saveFile,
  savePhoto,
  showInFolder,
} from "./bridge";
import { errorText, t } from "./i18n";
import { bytes, date, Dialog, Empty, Icon, SectionHead } from "./parts";
import type { SectionProps } from "./App";
import type { PhotoView } from "./types";

const PARALLEL = 4;
const MAX_ZOOM = 6;

// Thumbnails survive a change of section, for one phone at a time.
const thumbs = new Map<number, string>();
let thumbsPeer = "";

function cleanThumbs(peer: string) {
  if (thumbsPeer === peer) return;
  thumbs.forEach((url) => URL.revokeObjectURL(url));
  thumbs.clear();
  thumbsPeer = peer;
}

export function PhotosSection({
  snapshot,
  busy,
  run,
  fail,
  toast,
}: SectionProps) {
  const { photos, photosNext } = snapshot;
  const peer = snapshot.session?.peerId ?? "";
  cleanThumbs(peer);
  const [, redraw] = useState(0);
  const [viewing, setViewing] = useState<PhotoView | null>(null);
  const [selected, setSelected] = useState<Set<number>>(() => new Set());
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [removing, setRemoving] = useState(false);
  const asked = useRef(false);
  const hadPhotos = useRef(false);

  useEffect(() => {
    if (photos.length > 0) {
      asked.current = true;
      hadPhotos.current = true;
      return;
    }
    if (!peer) {
      asked.current = false;
      hadPhotos.current = false;
      return;
    }
    if (!asked.current || hadPhotos.current) {
      // First visit, or a new session: the daemon clears the list when the
      // phone reconnects, so ask again instead of showing an empty gallery.
      asked.current = true;
      hadPhotos.current = false;
      void run("photos", () => fetchPhotos(""));
    }
  }, [peer, photos.length, run]);

  useEffect(() => {
    setSelected(new Set());
  }, [peer]);

  // The poll gives a new array every second; only its ids matter here.
  const ids = photos.map((photo) => photo.mediaId).join();
  useEffect(() => {
    let cancelled = false;
    const queue = ids
      ? ids.split(",").map(Number).filter((id) => !thumbs.has(id))
      : [];
    async function work() {
      for (let id = queue.shift(); id !== undefined; id = queue.shift()) {
        try {
          const data = await fetchThumbnail(id);
          if (cancelled || thumbsPeer !== peer) return;
          thumbs.set(
            id,
            URL.createObjectURL(
              new Blob([new Uint8Array(data)], { type: "image/webp" }),
            ),
          );
          redraw((count) => count + 1);
        } catch {
          // Keep the placeholder; the next visit tries again.
        }
        if (cancelled) return;
      }
    }
    for (let worker = 0; worker < PARALLEL; worker += 1) void work();
    return () => {
      cancelled = true;
    };
  }, [ids, peer]);

  const chosen = photos.filter((photo) => selected.has(photo.mediaId));
  const allSelected = photos.length > 0 && chosen.length === photos.length;

  function toggleSelected(mediaId: number) {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(mediaId)) {
        next.delete(mediaId);
      } else {
        next.add(mediaId);
      }
      return next;
    });
  }

  function toggleAll() {
    setSelected(
      allSelected ? new Set() : new Set(photos.map((photo) => photo.mediaId)),
    );
  }

  async function queueChosen(folder: string | null) {
    const items = [...chosen];
    if (items.length === 0) return;
    try {
      for (const photo of items) {
        await savePhoto(
          photo.mediaId,
          photo.displayName || "photo.jpg",
          folder ?? "",
        );
      }
      setSelected(new Set());
      fail(null);
      toast({ text: t.photosQueued(items.length) });
    } catch (failure) {
      fail(failure);
    }
  }

  async function chooseFolder() {
    try {
      const folder = await pickFolder();
      if (folder) await queueChosen(folder);
    } catch (failure) {
      fail(failure);
    }
  }

  async function removeChosen() {
    if (chosen.length === 0) {
      setConfirmDelete(false);
      return;
    }
    setRemoving(true);
    const removed = new Set<number>();
    let problem: unknown = null;
    for (const photo of chosen) {
      try {
        await deletePhoto(photo.mediaId);
        removed.add(photo.mediaId);
      } catch (failure) {
        problem = failure;
        break;
      }
    }
    setRemoving(false);
    setConfirmDelete(false);
    setSelected(
      (current) => new Set([...current].filter((id) => !removed.has(id))),
    );
    if (problem !== null) {
      fail(problem);
    } else {
      fail(null);
      if (removed.size > 0) toast({ text: t.photosDeleted(removed.size) });
    }
  }

  function onDeleted(mediaId: number) {
    setSelected((current) => {
      const next = new Set(current);
      next.delete(mediaId);
      return next;
    });
    setViewing(null);
    fail(null);
    toast({ text: t.photosDeleted(1) });
  }

  return (
    <section className="section">
      <SectionHead title={t.photos}>
        {photos.length > 0 && (
          <button className="button" onClick={toggleAll}>
            {allSelected ? t.deselectAll : t.selectAll}
          </button>
        )}
        <button
          className="button"
          disabled={busy === "photos"}
          onClick={() => void run("photos", () => fetchPhotos(""))}
        >
          <Icon name="refresh" size={18} />
          {t.refresh}
        </button>
      </SectionHead>
      {chosen.length > 0 && (
        <div className="selection-bar card">
          <strong className="selection-count">
            {t.selectedCount(chosen.length)}
          </strong>
          <div className="selection-actions">
            <button className="button" onClick={() => void queueChosen(null)}>
              <Icon name="save" size={18} />
              {t.savePhoto}
            </button>
            <button className="button" onClick={() => void chooseFolder()}>
              <Icon name="files" size={18} />
              {t.saveToFolder}
            </button>
            <button
              className="button danger"
              onClick={() => setConfirmDelete(true)}
            >
              <Icon name="trash" size={18} />
              {t.delete}
            </button>
            <button
              className="button quiet"
              onClick={() => setSelected(new Set())}
            >
              {t.deselectAll}
            </button>
          </div>
        </div>
      )}
      {photos.length === 0 ? (
        <Empty
          icon="photos"
          title={busy === "photos" ? t.loading : t.noPhotos}
          hint={busy === "photos" ? undefined : t.noPhotosHint}
        />
      ) : (
        <ul className="photo-grid">
          {photos.map((photo) => {
            const name = photo.displayName || t.photo;
            const url = thumbs.get(photo.mediaId);
            const isSelected = selected.has(photo.mediaId);
            return (
              <li key={photo.mediaId} className="photo-cell">
                <button
                  className="photo"
                  aria-label={`${t.openPhoto(name)}, ${date(photo.dateTakenUnixMs)}`}
                  onClick={() => setViewing(photo)}
                >
                  {url && <img src={url} alt="" loading="lazy" />}
                </button>
                <button
                  className={
                    isSelected ? "photo-check selected" : "photo-check"
                  }
                  aria-label={
                    isSelected ? t.unselectPhoto(name) : t.selectPhoto(name)
                  }
                  aria-pressed={isSelected}
                  onClick={() => toggleSelected(photo.mediaId)}
                >
                  {isSelected && <Icon name="check" size={16} />}
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {photosNext !== null && photos.length > 0 && (
        <button
          className="button centered"
          disabled={busy === "photos-more"}
          onClick={() => void run("photos-more", () => fetchPhotos(photosNext))}
        >
          {busy === "photos-more" ? t.loading : t.loadMore}
        </button>
      )}
      {confirmDelete && (
        <Dialog
          title={t.deletePhotosTitle(chosen.length)}
          onClose={() => {
            if (!removing) setConfirmDelete(false);
          }}
        >
          <p>{t.deletePhotosBody}</p>
          <footer className="dialog-actions">
            <button
              className="button"
              autoFocus
              disabled={removing}
              onClick={() => setConfirmDelete(false)}
            >
              {t.cancel}
            </button>
            <button
              className="button danger"
              disabled={removing}
              onClick={() => void removeChosen()}
            >
              <Icon name="trash" size={18} />
              {t.delete}
            </button>
          </footer>
        </Dialog>
      )}
      {viewing && (
        <Viewer
          key={viewing.mediaId}
          photo={viewing}
          onClose={() => setViewing(null)}
          onDeleted={onDeleted}
        />
      )}
    </section>
  );
}

function Viewer({
  photo,
  onClose,
  onDeleted,
}: {
  photo: PhotoView;
  onClose: () => void;
  onDeleted: (mediaId: number) => void;
}) {
  const [preview, setPreview] = useState<string | null>(null);
  const [original, setOriginal] = useState<string | null>(null);
  const [full, setFull] = useState(false);
  const [loadingFull, setLoadingFull] = useState(true);
  const [fullProblem, setFullProblem] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [folder, setFolder] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [zoom, setZoom] = useState(1);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const frameRef = useRef<HTMLDivElement>(null);
  const drag = useRef<{
    x: number;
    y: number;
    ox: number;
    oy: number;
  } | null>(null);
  const name = photo.displayName || "photo.jpg";
  const shown = original ?? preview;

  useEffect(() => {
    let cancelled = false;
    const urls: string[] = [];
    function objectUrl(data: number[], mime: string): string {
      const url = URL.createObjectURL(
        new Blob([new Uint8Array(data)], { type: mime }),
      );
      urls.push(url);
      return url;
    }
    // Show the quick preview first; the original file replaces it when ready.
    fetchThumbnail(photo.mediaId, 1600)
      .then(
        (data) => {
          if (!cancelled) setPreview(objectUrl(data, "image/webp"));
        },
        (failure) => {
          if (!cancelled) setProblem(errorText(failure));
        },
      )
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    fetchPhotoFull(photo.mediaId)
      .then(
        (data) => {
          if (cancelled) return;
          setOriginal(objectUrl(data, photo.mime || "image/jpeg"));
          setFull(true);
          setProblem(null);
        },
        (failure) => {
          if (!cancelled) setFullProblem(errorText(failure));
        },
      )
      .finally(() => {
        if (!cancelled) setLoadingFull(false);
      });
    return () => {
      cancelled = true;
      for (const url of urls) URL.revokeObjectURL(url);
    };
  }, [photo.mediaId, photo.mime]);

  useEffect(() => {
    if (zoom === 1) {
      setOffset((current) =>
        current.x === 0 && current.y === 0 ? current : { x: 0, y: 0 },
      );
    }
  }, [zoom]);

  useEffect(() => {
    const frame = frameRef.current;
    if (!frame || !shown) return;
    function onWheel(event: WheelEvent) {
      event.preventDefault();
      const factor = event.deltaY < 0 ? 1.2 : 1 / 1.2;
      setZoom((current) =>
        Math.min(MAX_ZOOM, Math.max(1, current * factor)),
      );
    }
    frame.addEventListener("wheel", onWheel, { passive: false });
    return () => frame.removeEventListener("wheel", onWheel);
  }, [shown]);

  function resetZoom() {
    setZoom(1);
    setOffset({ x: 0, y: 0 });
  }

  function toggleZoom() {
    if (zoom > 1) {
      resetZoom();
    } else {
      setZoom(2);
    }
  }

  function onPointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    if (zoom <= 1) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = {
      x: event.clientX,
      y: event.clientY,
      ox: offset.x,
      oy: offset.y,
    };
  }

  function onPointerMove(event: ReactPointerEvent<HTMLDivElement>) {
    const start = drag.current;
    if (!start) return;
    setOffset({
      x: start.ox + event.clientX - start.x,
      y: start.oy + event.clientY - start.y,
    });
  }

  function onPointerUp(event: ReactPointerEvent<HTMLDivElement>) {
    if (!drag.current) return;
    drag.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
  }

  async function save(choose: boolean) {
    setProblem(null);
    setNote(null);
    setFolder(null);
    setSaving(true);
    try {
      let target = "";
      if (choose) {
        const picked = await saveFile(name);
        if (!picked) return;
        target = picked;
      }
      const next = await savePhoto(photo.mediaId, name, target);
      // The destination folder comes from the transfer the daemon just queued.
      const queued = [...next.transfers].reverse().find(
        (item) =>
          item.kind === "photo" &&
          item.name === name &&
          (item.state === "queued" ||
            item.state === "running" ||
            item.state === "done"),
      );
      if (queued?.detail) setFolder(queued.detail);
      setNote(t.transferAdded);
    } catch (failure) {
      setProblem(errorText(failure));
    } finally {
      setSaving(false);
    }
  }

  async function remove() {
    setDeleting(true);
    setProblem(null);
    try {
      await deletePhoto(photo.mediaId);
      onDeleted(photo.mediaId);
    } catch (failure) {
      setProblem(errorText(failure));
      setConfirming(false);
    } finally {
      setDeleting(false);
    }
  }

  const working = saving || deleting;
  return (
    <Dialog title={photo.displayName || t.photo} onClose={onClose} wide>
      <div
        ref={frameRef}
        className={zoom > 1 ? "viewer zoomed" : "viewer"}
        onDoubleClick={toggleZoom}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      >
        {shown ? (
          <img
            src={shown}
            alt={photo.displayName || t.photo}
            draggable={false}
            style={{
              transform: `translate(${offset.x}px, ${offset.y}px) scale(${zoom})`,
            }}
            onError={() => {
              // A format the webview cannot decode (for example HEIC) keeps
              // the WebP preview instead of showing a broken image.
              if (original) {
                setOriginal(null);
                setFull(false);
              }
            }}
          />
        ) : (
          <p className="note">
            {loading || loadingFull ? t.photoLoading : t.photoNoPreview}
          </p>
        )}
      </div>
      <div className="viewer-bar">
        <div className="viewer-zoom" role="group" aria-label={t.zoomReset}>
          <button
            className="button"
            disabled={!shown || zoom <= 1}
            aria-label={t.zoomOut}
            onClick={() => setZoom((value) => Math.max(1, value / 1.25))}
          >
            <Icon name="minus" size={18} />
          </button>
          <button
            className="button"
            disabled={!shown}
            aria-label={t.zoomReset}
            onClick={resetZoom}
          >
            {Math.round(zoom * 100)}%
          </button>
          <button
            className="button"
            disabled={!shown || zoom >= MAX_ZOOM}
            aria-label={t.zoomIn}
            onClick={() =>
              setZoom((value) => Math.min(MAX_ZOOM, value * 1.25))
            }
          >
            <Icon name="plus" size={18} />
          </button>
        </div>
        <span className="note viewer-quality" role="status">
          {full ? t.photoFull : loadingFull ? t.photoFullLoading : ""}
        </span>
      </div>
      {shown && <p className="note viewer-hint">{t.zoomHint}</p>}
      <p className="note">
        {date(photo.dateTakenUnixMs)}, {photo.width} × {photo.height},{" "}
        {bytes(photo.sizeBytes)}
      </p>
      {fullProblem && !full && (
        <p className="note" role="status">
          {fullProblem}
        </p>
      )}
      {problem && (
        <p className="note warn" role="alert">
          {problem}
        </p>
      )}
      {note && (
        <p className="note" role="status">
          {note}{" "}
          {folder && (
            <button
              className="button quiet"
              onClick={() =>
                void showInFolder(folder).catch((failure) =>
                  setProblem(errorText(failure)),
                )
              }
            >
              {t.openFolder}
            </button>
          )}
        </p>
      )}
      {confirming ? (
        <>
          <p>{t.deletePhotoBody}</p>
          <footer className="dialog-actions">
            <button
              className="button"
              autoFocus
              disabled={deleting}
              onClick={() => setConfirming(false)}
            >
              {t.cancel}
            </button>
            <button
              className="button danger"
              disabled={deleting}
              onClick={() => void remove()}
            >
              <Icon name="trash" size={18} />
              {t.delete}
            </button>
          </footer>
        </>
      ) : (
        <footer className="dialog-actions">
          <button
            className="button"
            disabled={working}
            onClick={() => setConfirming(true)}
          >
            <Icon name="trash" size={18} />
            {t.delete}
          </button>
          <button
            className="button"
            disabled={working}
            onClick={() => void save(true)}
          >
            {t.saveAs}
          </button>
          <button
            className="button primary"
            disabled={working}
            onClick={() => void save(false)}
          >
            <Icon name="save" size={18} />
            {saving ? t.saving : t.savePhoto}
          </button>
        </footer>
      )}
    </Dialog>
  );
}
