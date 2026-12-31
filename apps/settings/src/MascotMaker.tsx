import { useState } from "react";
import {
  exportMascot,
  importMascot,
  readMascot,
  type MadeMascot,
  type MascotDesign,
} from "./config";
import type { Texts } from "./i18n";
import { MascotPreview } from "./MascotPreview";

/** Local only: import a mascot from a `.txt` / `.json` file or pasted text,
 *  preview it, then use it; export a saved one back to a text file under
 *  `data/mascots/`. Nothing changes on the Dock until "使用" is chosen.
 *  Labels here are plain Chinese on purpose (local import/export wording). */
export function MascotMaker({
  t,
  saved,
  enabled,
  onUse,
}: {
  t: Texts;
  saved: MascotDesign | null;
  enabled: boolean;
  onUse: (made: MadeMascot) => void;
}) {
  const [draft, setDraft] = useState<MadeMascot | null>(null);
  const [pasted, setPasted] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [used, setUsed] = useState("");
  const [exported, setExported] = useState("");
  const show = async (made: Promise<MadeMascot | null>) => {
    setProblem("");
    setUsed("");
    setExported("");
    setBusy(true);
    try {
      const mascot = await made;
      if (mascot) setDraft(mascot);
      return Boolean(mascot);
    } catch (error) {
      setProblem(
        typeof error === "string" && error
          ? error
          : "这个文件不是有效的吉祥物格式",
      );
      return false;
    } finally {
      setBusy(false);
    }
  };
  const paste = async () => {
    if (await show(readMascot(pasted))) setPasted("");
  };
  const exportDesign = async (design: MascotDesign) => {
    setProblem("");
    setBusy(true);
    try {
      setExported(await exportMascot(design));
    } catch (error) {
      setProblem(typeof error === "string" && error ? error : "导出失败");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mascot-maker">
      <p>从本地文件导入吉祥物（.txt / .json），或把吉祥物文本粘贴到下面。</p>
      <div className="mascot-maker-row">
        <button
          type="button"
          className="push push-primary"
          disabled={busy}
          data-busy={busy || undefined}
          onClick={() => void show(importMascot())}
        >
          <span className={busy ? "shimmer-text" : undefined}>
            {busy ? t.mascotWait : "导入吉祥物"}
          </span>
        </button>
        <button
          type="button"
          className="push"
          disabled={busy || !saved}
          onClick={() => saved && void exportDesign(saved)}
        >
          {saved ? `导出当前吉祥物「${saved.name}」` : "导出当前吉祥物"}
        </button>
      </div>
      {used ? (
        <p role="status">{t.mascotInUse.replace("{name}", used)}</p>
      ) : null}
      {exported ? (
        <p role="status">已导出到：{exported}</p>
      ) : null}
      {problem ? <p role="alert">{problem}</p> : null}
      {draft ? (
        <div className="mascot-maker-draft">
          <MascotPreview character="custom" art={draft.art} enabled={enabled} />
          <div>
            <strong dir="auto">{draft.design.name}</strong>
            <div className="mascot-maker-row">
              <button
                type="button"
                className="push push-primary"
                onClick={() => {
                  onUse(draft);
                  setUsed(draft.design.name);
                  setDraft(null);
                }}
              >
                {t.mascotMakeUse}
              </button>
              <button
                type="button"
                className="push"
                disabled={busy}
                onClick={() => void exportDesign(draft.design)}
              >
                导出这个吉祥物
              </button>
            </div>
          </div>
        </div>
      ) : null}
      <textarea
        className="text-input"
        rows={3}
        dir="ltr"
        spellCheck={false}
        aria-label="粘贴吉祥物文本"
        placeholder="在此粘贴吉祥物文本"
        value={pasted}
        onChange={(event) => {
          setPasted(event.target.value);
          if (problem) setProblem("");
        }}
      />
      <div className="mascot-maker-row">
        <button
          type="button"
          className="push"
          disabled={!pasted.trim() || busy}
          data-busy={busy || undefined}
          onClick={() => void paste()}
        >
          读取粘贴内容
        </button>
      </div>
    </div>
  );
}
