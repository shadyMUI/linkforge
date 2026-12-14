import { useEffect, useRef, useState } from "react";
import { fetchPhotos, fetchThumbnail, saveFile, savePhoto } from "./bridge";
import { errorText, t } from "./i18n";
import { bytes, date, Dialog, Empty, Icon, SectionHead } from "./parts";
import type { SectionProps } from "./App";
import type { PhotoView } from "./types";

const PARALLEL = 4;

// Thumbnails survive a change of section, for one phone at a time.
const thumbs = new Map<number, string>();
let thumbsPeer = "";

function cleanThumbs(peer: string) {
  if (thumbsPeer === peer) return;
  thumbs.forEach((url) => URL.revokeObjectURL(url));
  thumbs.clear();
  thumbsPeer = peer;
}

export function PhotosSection({ snapshot, busy, run, toast }: SectionProps) {
  const { photos, photosNext } = snapshot;
  const peer = snapshot.session?.peerId ?? "";
  cleanThumbs(peer);
  const [, redraw] = useState(0);
  const [viewing, setViewing] = useState<PhotoView | null>(null);
  const asked = useRef(false);

  useEffect(() => {
    if (!asked.current && photos.length === 0) {
      asked.current = true;
      void run("photos", () => fetchPhotos(""));
    }
  }, [photos.length, run]);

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

  return (
    <section className="section">
      <SectionHead title={t.photos}>
        <button
          className="button"
          disabled={busy === "photos"}
          onClick={() => void run("photos", () => fetchPhotos(""))}
        >
          <Icon name="refresh" size={18} />
          {t.refresh}
        </button>
      </SectionHead>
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
            return (
              <li key={photo.mediaId}>
                <button
                  className="photo"
                  aria-label={`${t.openPhoto(name)}, ${date(photo.dateTakenUnixMs)}`}
                  onClick={() => setViewing(photo)}
                >
                  {url && <img src={url} alt="" loading="lazy" />}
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
      {viewing && (
        <Viewer
          key={viewing.mediaId}
          photo={viewing}
          onClose={() => setViewing(null)}
          onSaved={(path) => toast({ text: t.savedTo(path) })}
        />
      )}
    </section>
  );
}

function Viewer({
  photo,
  onClose,
  onSaved,
}: {
  photo: PhotoView;
  onClose: () => void;
  onSaved: (path: string) => void;
}) {
  const [preview, setPreview] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const name = photo.displayName || "photo.jpg";

  useEffect(() => {
    let url: string | null = null;
    let cancelled = false;
    fetchThumbnail(photo.mediaId, 1600)
      .then(
        (data) => {
          if (cancelled) return;
          url = URL.createObjectURL(
            new Blob([new Uint8Array(data)], { type: photo.mime || "image/jpeg" }),
          );
          setPreview(url);
        },
        (failure) => {
          if (!cancelled) setProblem(errorText(failure));
        },
      )
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
      if (url) URL.revokeObjectURL(url);
    };
  }, [photo.mediaId, photo.mime]);

  async function save(choose: boolean) {
    setProblem(null);
    setNote(null);
    setSaving(true);
    try {
      let target = "";
      if (choose) {
        const picked = await saveFile(name);
        if (!picked) return;
        target = picked;
      }
      const saved = await savePhoto(photo.mediaId, name, target);
      setNote(t.savedTo(saved));
      onSaved(saved);
    } catch (failure) {
      setProblem(errorText(failure));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog title={photo.displayName || t.photo} onClose={onClose} wide>
      <div className="viewer">
        {preview ? (
          <img src={preview} alt={photo.displayName || t.photo} />
        ) : (
          <p className="note">{loading ? t.photoLoading : t.photoNoPreview}</p>
        )}
      </div>
      <p className="note">
        {date(photo.dateTakenUnixMs)}, {photo.width} × {photo.height},{" "}
        {bytes(photo.sizeBytes)}
      </p>
      {problem && (
        <p className="note warn" role="alert">
          {problem}
        </p>
      )}
      {note && <p className="note" role="status">{note}</p>}
      <footer className="dialog-actions">
        <button className="button" disabled={saving} onClick={() => void save(true)}>
          {t.saveAs}
        </button>
        <button
          className="button primary"
          disabled={saving}
          onClick={() => void save(false)}
        >
          <Icon name="save" size={18} />
          {saving ? t.saving : t.savePhoto}
        </button>
      </footer>
    </Dialog>
  );
}
