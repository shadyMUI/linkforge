import { useEffect, useRef, useState } from "react";
import {
  deleteFile,
  downloadFile,
  listFiles,
  pickFiles,
  renameFile,
  saveFile,
  uploadFile,
} from "./bridge";
import { errorText, t } from "./i18n";
import { bytes, date, Dialog, Empty, Icon, SectionHead } from "./parts";
import type { SectionProps } from "./App";
import type { FileView } from "./types";

/** Folders above the user's storage, for example `/storage/emulated/0`. */
const ROOT_DEPTH = 3;

type Step = { kind: "menu" | "rename" | "delete"; file: FileView };

export function FilesSection({
  snapshot,
  busy,
  run,
  fail,
  toast,
}: SectionProps) {
  const { files, filesPath, filesWritable, filesError, filesMore } = snapshot;
  const [step, setStep] = useState<Step | null>(null);
  const [copying, setCopying] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const session = snapshot.session?.sessionId ?? "";
  const peer = snapshot.session?.peerId ?? "";
  const askedIn = useRef("");
  const last = useRef({ peer, path: "" });

  useEffect(() => {
    setSelected(new Set());
  }, [filesPath]);

  useEffect(() => {
    if (filesPath) {
      askedIn.current = "";
      last.current = { peer, path: filesPath };
      return;
    }
    if (session && askedIn.current !== session) {
      // First visit, or a new session: the daemon clears the list when the
      // phone reconnects, so open the last folder of that phone again.
      askedIn.current = session;
      const path = last.current.peer === peer ? last.current.path : "";
      void run("files", () => listFiles(path));
    }
  }, [session, peer, filesPath, run]);

  // When an upload to this folder finishes, show the new file.
  const doneUploads = snapshot.transfers
    .filter(
      (item) =>
        item.kind === "upload" && item.state === "done" && item.detail === filesPath,
    )
    .map((item) => item.id)
    .join();
  const folder = useRef(filesPath);
  const seenUploads = useRef(doneUploads);
  useEffect(() => {
    if (folder.current !== filesPath) {
      folder.current = filesPath;
      seenUploads.current = doneUploads;
      return;
    }
    if (seenUploads.current !== doneUploads) {
      seenUploads.current = doneUploads;
      if (filesPath) void run("files", () => listFiles(filesPath));
    }
  }, [doneUploads, filesPath, run]);

  const parts = filesPath.split("/").filter(Boolean);
  const crumbs = parts.slice(ROOT_DEPTH).map((name, index) => ({
    name,
    path: `/${parts.slice(0, ROOT_DEPTH + index + 1).join("/")}`,
  }));
  const root = `/${parts.slice(0, ROOT_DEPTH).join("/")}`;
  const go = (path: string) => void run("files", () => listFiles(path));

  /** One picker or command at a time; the transfer shows in its own panel. */
  async function copy(work: () => Promise<void>) {
    setCopying(true);
    try {
      await work();
    } catch (failure) {
      fail(failure);
    } finally {
      setCopying(false);
    }
  }

  const save = (file: FileView, choose: boolean) => {
    setStep(null);
    void copy(async () => {
      let target = "";
      if (choose) {
        const picked = await saveFile(file.name);
        if (!picked) return;
        target = picked;
      }
      await run("transfer", () => downloadFile(file.path, target), {
        text: t.transferAdded,
      });
    });
  };

  const send = () =>
    void copy(async () => {
      const picked = await pickFiles();
      if (picked.length === 0) return;
      let sent = 0;
      for (const path of picked) {
        if (await run("transfer", () => uploadFile(path, filesPath))) {
          sent += 1;
        }
      }
      if (sent > 0) {
        toast({ text: t.filesAdded(sent) });
      }
    });

  const toggle = (path: string) =>
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });

  const downloadSelected = () =>
    void copy(async () => {
      const chosen = files.filter((file) => !file.isDir && selected.has(file.path));
      if (chosen.length === 0) return;
      let saved = 0;
      for (const file of chosen) {
        if (await run("transfer", () => downloadFile(file.path, ""))) {
          saved += 1;
        }
      }
      if (saved > 0) {
        setSelected(new Set());
        toast({ text: t.filesAdded(saved) });
      }
    });

  return (
    <section className="section">
      <SectionHead title={t.files}>
        <button
          className="button"
          disabled={busy === "files"}
          onClick={() => go(filesPath)}
        >
          <Icon name="refresh" size={18} />
          {t.refresh}
        </button>
        {selected.size > 0 && (
          <>
            <button
              className="button"
              disabled={copying}
              onClick={() => setSelected(new Set())}
            >
              {t.clearSelection}
            </button>
            <button
              className="button primary"
              disabled={copying}
              onClick={downloadSelected}
            >
              <Icon name="save" size={18} />
              {t.downloadSelected(selected.size)}
            </button>
          </>
        )}
        <button
          className="button primary"
          disabled={!filesWritable || !filesPath || copying}
          onClick={send}
        >
          <Icon name="upload" size={18} />
          {copying ? t.copying : t.sendFile}
        </button>
      </SectionHead>
      <nav className="crumbs" aria-label={t.path}>
        <button
          className="button quiet"
          aria-current={crumbs.length === 0 ? "location" : undefined}
          onClick={() => go(filesPath ? root : "")}
        >
          {t.phoneStorage}
        </button>
        {crumbs.map((crumb, index) => (
          <span key={crumb.path}>
            <Icon name="chevron" size={16} />
            <button
              className="button quiet"
              aria-current={index === crumbs.length - 1 ? "location" : undefined}
              onClick={() => go(crumb.path)}
            >
              {crumb.name}
            </button>
          </span>
        ))}
      </nav>
      <p className="note">{t.dragHint}</p>
      {filesError && (
        <p className="note warn" role="alert">
          {errorText(filesError)}
        </p>
      )}
      {filesMore && <p className="note">{t.filesMore(files.length)}</p>}
      {files.length === 0 ? (
        <Empty
          icon="files"
          title={busy === "files" ? t.loading : t.emptyFolder}
          hint={busy === "files" ? undefined : t.emptyFolderHint}
        />
      ) : (
        <ul className="rows card">
          {files.map((file) => (
            <li key={file.path} className="row">
              {!file.isDir && (
                <label className="row-check-hit" title={t.selectFile(file.name)}>
                  <input
                    type="checkbox"
                    className="row-check"
                    checked={selected.has(file.path)}
                    aria-label={t.selectFile(file.name)}
                    onChange={() => toggle(file.path)}
                  />
                </label>
              )}
              <button
                className="row-button"
                onClick={() =>
                  file.isDir ? go(file.path) : setStep({ kind: "menu", file })
                }
              >
                <span className={file.isDir ? "file-icon folder" : "file-icon"}>
                  <Icon name={file.isDir ? "files" : "file"} size={24} />
                </span>
                <span className="row-main">
                  <strong>{file.name}</strong>
                  <span>
                    {file.isDir ? t.folder : bytes(file.sizeBytes)}
                    {file.mtimeUnixMs > 0 && `, ${date(file.mtimeUnixMs)}`}
                  </span>
                </span>
              </button>
              {!file.isDir && (
                <button
                  className="icon-button"
                  aria-label={`${t.saveDownload}: ${file.name}`}
                  title={t.saveDownload}
                  disabled={copying}
                  onClick={() => save(file, false)}
                >
                  <Icon name="save" />
                </button>
              )}
              <button
                className="icon-button"
                aria-label={t.moreActions(file.name)}
                title={t.moreActions(file.name)}
                onClick={() => setStep({ kind: "menu", file })}
              >
                <Icon name="more" />
              </button>
            </li>
          ))}
        </ul>
      )}

      {step?.kind === "menu" && (
        <Dialog title={step.file.name} onClose={() => setStep(null)}>
          <div className="action-list">
            {!step.file.isDir && (
              <>
                <button disabled={copying} onClick={() => save(step.file, false)}>
                  <Icon name="save" /> {t.saveDownload}
                </button>
                <button disabled={copying} onClick={() => save(step.file, true)}>
                  <Icon name="files" /> {t.saveAs}
                </button>
              </>
            )}
            <button onClick={() => setStep({ kind: "rename", file: step.file })}>
              <Icon name="edit" /> {t.rename}
            </button>
            <button
              className="warn"
              onClick={() => setStep({ kind: "delete", file: step.file })}
            >
              <Icon name="trash" /> {t.delete}
            </button>
          </div>
        </Dialog>
      )}
      {step?.kind === "rename" && (
        <Rename
          file={step.file}
          onClose={() => setStep(null)}
          onRename={(name) => {
            setStep(null);
            void run("rename", () => renameFile(step.file.path, name), {
              text: t.renamed(name),
            });
          }}
        />
      )}
      {step?.kind === "delete" && (
        <Dialog
          title={t.deleteTitle(step.file.name)}
          onClose={() => setStep(null)}
        >
          <p>{step.file.isDir ? t.deleteFolderBody : t.deleteFileBody}</p>
          <footer className="dialog-actions">
            <button className="button" autoFocus onClick={() => setStep(null)}>
              {t.cancel}
            </button>
            <button
              className="button danger"
              onClick={() => {
                setStep(null);
                void run("delete", () => deleteFile(step.file.path), {
                  text: t.deleted,
                });
              }}
            >
              {t.delete}
            </button>
          </footer>
        </Dialog>
      )}
    </section>
  );
}

function Rename({
  file,
  onClose,
  onRename,
}: {
  file: FileView;
  onClose: () => void;
  onRename: (name: string) => void;
}) {
  const [name, setName] = useState(file.name);
  const clean = name.trim();
  return (
    <Dialog title={t.rename} onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (clean && clean !== file.name) onRename(clean);
        }}
      >
        <label className="stacked">
          {t.newName}
          <input
            autoFocus
            className="field"
            value={name}
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        <footer className="dialog-actions">
          <button type="button" className="button" onClick={onClose}>
            {t.cancel}
          </button>
          <button
            type="submit"
            className="button primary"
            disabled={!clean || clean === file.name}
          >
            {t.rename}
          </button>
        </footer>
      </form>
    </Dialog>
  );
}
