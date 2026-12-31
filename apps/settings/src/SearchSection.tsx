import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  type SearchConfig,
  type SearchMonitor,
  type SearchStatus,
  type SearchStyle,
  loadSearchStatus,
  suspendSearchHotkey,
} from "./config";
import {
  Card,
  Row,
  Select,
  Slider,
  SubRow,
  Toggle,
  VisualChoices,
} from "./controls";
import { LaunchStylePreview } from "./visuals";
import type { Texts } from "./i18n";
import { KindIcon, type KindId } from "./icons";

/** The search process applies a change a moment after it is saved. */
const STATUS_DELAY_MS = 700;
interface KeyPress {
  keyCode: number;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}

/**
 * A key press written as `muelle_config::Hotkey` reads it. `undefined` while
 * only modifiers are down; `null` for a combination that cannot be claimed.
 */
/** As `muelle_config::Hotkey::DEFAULT`: Windows Search's own shortcut. */
export const DEFAULT_HOTKEY = "Win+S";

export function shortcutFrom(press: KeyPress): string | null | undefined {
  const { keyCode } = press;
  if ([16, 17, 18, 91, 92].includes(keyCode)) return undefined;
  const key =
    keyCode === 32
      ? "Space"
      : (keyCode >= 48 && keyCode <= 57) || (keyCode >= 65 && keyCode <= 90)
        ? String.fromCharCode(keyCode)
        : keyCode >= 112 && keyCode <= 123
          ? `F${keyCode - 111}`
          : null;
  // Without Ctrl, Alt or Win a global shortcut would swallow typing.
  if (!key || !(press.ctrlKey || press.altKey || press.metaKey)) return null;
  const shortcut = [
    press.metaKey ? "Win" : null,
    press.ctrlKey ? "Ctrl" : null,
    press.altKey ? "Alt" : null,
    press.shiftKey ? "Shift" : null,
    key,
  ]
    .filter(Boolean)
    .join("+");
  // Alt+F4 must keep closing windows.
  return shortcut === "Alt+F4" ? null : shortcut;
}

interface SearchSectionProps {
  t: Texts;
  search: SearchConfig;
  onChange: (patch: Partial<SearchConfig>) => void;
  /** Writes pending changes now; resolves to `false` if that failed. */
  flush: () => Promise<boolean>;
}

type RecordedShortcutEvent =
  | { kind: "shortcut"; shortcut: string }
  | { kind: "rejected" }
  | { kind: "cancel" };

const MODIFIER_KEYS = new Set(["Alt", "Control", "Shift", "Meta"]);

export function SearchSection({
  t,
  search,
  onChange,
  flush,
}: SearchSectionProps) {
  const [status, setStatus] = useState<SearchStatus | null>(null);
  const [recording, setRecording] = useState(false);
  const [rejected, setRejected] = useState(false);
  const [failed, setFailed] = useState(false);
  const held = useRef(false);
  /** The key release that follows a recorded press must not press the button. */
  const swallowRelease = useRef(false);
  const stopRecordingRef = useRef<(shortcut?: string) => void>(() => {});

  useEffect(() => {
    let alive = true;
    const read = () => {
      loadSearchStatus()
        .then((found) => {
          if (alive) setStatus(found);
        })
        .catch(() => {});
    };
    const timer = window.setTimeout(read, STATUS_DELAY_MS);
    window.addEventListener("focus", read);
    return () => {
      alive = false;
      window.clearTimeout(timer);
      window.removeEventListener("focus", read);
    };
  }, [search.enabled, search.hotkey, search.everything, search.everythingAutostart]);

  // WebView2 intercepts OS/browser accelerators such as Alt+Space before DOM
  // keydown; the native controller forwards them here while recording.
  useEffect(() => {
    let alive = true;
    let unlisten: (() => void) | undefined;
    void listen<RecordedShortcutEvent>(
      "search-shortcut-recorded",
      ({ payload }) => {
        if (!alive || !held.current) return;
        swallowRelease.current = true;
        if (payload.kind === "cancel") stopRecordingRef.current();
        else if (payload.kind === "rejected") setRejected(true);
        else if (payload.kind === "shortcut")
          stopRecordingRef.current(payload.shortcut);
      },
    )
      .then((stop) => {
        if (alive) unlisten = stop;
        else stop();
      })
      .catch(() => {});
    return () => {
      alive = false;
      unlisten?.();
    };
  }, []);

  // Leaving the page while recording gives the shortcut back.
  useEffect(
    () => () => {
      if (held.current) void suspendSearchHotkey(false).catch(() => {});
    },
    [],
  );

  const run = (action: () => Promise<unknown>) => {
    setFailed(false);
    action().catch(() => setFailed(true));
  };

  const record = () => {
    held.current = true;
    swallowRelease.current = false;
    setRejected(false);
    setRecording(true);
    run(() => suspendSearchHotkey(true));
  };

  const stopRecording = (shortcut?: string) => {
    if (!held.current) return;
    held.current = false;
    setRecording(false);
    if (shortcut) onChange({ hotkey: shortcut });
    // The search process reads the new shortcut from the saved file.
    run(async () => {
      await flush();
      await suspendSearchHotkey(false);
      if (shortcut) setStatus(await loadSearchStatus());
    });
  };
  stopRecordingRef.current = stopRecording;

  const shortcutHint = recording
    ? rejected
      ? t.searchShortcutInvalid
      : t.searchShortcutRecording
    : !status
      ? t.searchShortcutHint
      : !status.running
        ? t.searchNotRunning
        : !status.hotkey
          ? t.searchShortcutNone
          : status.hotkey !== search.hotkey
            ? t.searchShortcutTaken.replace("{shortcut}", status.hotkey)
            : t.searchShortcutHint;

  const toggle = (
    key: "everything" | "everythingAutostart" | "dockEntry",
    label: string,
    hint?: string,
    kind?: KindId,
  ) => (
    <Row icon={kind && <KindIcon kind={kind} />} label={label} hint={hint}>
      <Toggle
        label={label}
        checked={search[key] !== false}
        onChange={(on) => onChange({ [key]: on })}
      />
    </Row>
  );

  return (
    <>
      <Card>
        <Row label={t.searchEnabled} hint={t.searchEnabledHint}>
          <Toggle
            label={t.searchEnabled}
            checked={search.enabled}
            onChange={(enabled) => onChange({ enabled })}
          />
        </Row>
        <SubRow
          label={t.searchStyle}
          hint={t.searchStyleHint}
          stacked
          open={search.enabled}
        >
          <VisualChoices<SearchStyle>
            label={t.searchStyle}
            hideLabel
            value={search.style}
            options={(
              [
                ["spotlight", t.searchStyleSpotlight],
                ["launchpad", t.searchStyleLaunchpad],
                ["both", t.searchStyleBoth],
              ] as const
            ).map(([value, label]) => ({
              value,
              label,
              preview: <LaunchStylePreview style={value} />,
            }))}
            onChange={(style) => onChange({ style })}
          />
        </SubRow>
        <SubRow
          label={t.searchBlur}
          hint={t.searchBlurHint}
          open={search.enabled && search.style !== "spotlight"}
        >
          <Toggle
            label={t.searchBlur}
            checked={search.launchBlur}
            onChange={(launchBlur) => onChange({ launchBlur })}
          />
        </SubRow>
        <SubRow
          label={t.searchBackgroundDim}
          open={search.enabled && search.style !== "spotlight"}
        >
          <Slider
            label={t.searchBackgroundDim}
            value={search.launchDim}
            min={0}
            max={80}
            unit="%"
            onChange={(launchDim) => onChange({ launchDim })}
          />
        </SubRow>
        {/* Launchpad alone opens with the Windows key and leaves the shortcut free. */}
        <SubRow
          label={t.searchShortcut}
          hint={shortcutHint}
          open={search.enabled && search.style !== "launchpad"}
        >
          <div className="push-group">
            {/* Windows keeps Win+S to itself, so it cannot be recorded back. */}
            {search.hotkey !== DEFAULT_HOTKEY && !recording ? (
              <button
                type="button"
                className="push"
                onClick={() => onChange({ hotkey: DEFAULT_HOTKEY })}
              >
                {t.searchShortcutReset.replace("{shortcut}", DEFAULT_HOTKEY)}
              </button>
            ) : null}
            <button
              type="button"
              className={recording ? "push push-primary" : "push"}
              aria-label={`${t.searchShortcut}: ${search.hotkey}`}
              onClick={() => {
                if (!recording) record();
              }}
              onBlur={() => stopRecording()}
              onKeyDown={(event) => {
                if (!recording) {
                  swallowRelease.current = false;
                  return;
                }
                // Tab still moves on, which ends the recording.
                if (event.key === "Tab" && !event.altKey && !event.ctrlKey)
                  return;
                event.preventDefault();
                swallowRelease.current = true;
                if (event.key === "Escape") return stopRecording();
                const shortcut = shortcutFrom(event);
                if (shortcut === null) setRejected(true);
                else if (shortcut) stopRecording(shortcut);
              }}
              // Releasing Space (even after releasing Alt first) must not press the button again.
              onKeyUp={(event) => {
                if (swallowRelease.current) {
                  event.preventDefault();
                  if (!MODIFIER_KEYS.has(event.key))
                    swallowRelease.current = false;
                }
              }}
            >
              <span dir="ltr">{recording ? "…" : search.hotkey}</span>
            </button>
          </div>
        </SubRow>
        <SubRow label={t.searchMonitor} open={search.enabled}>
          <Select<SearchMonitor>
            label={t.searchMonitor}
            value={search.monitor}
            options={[
              { value: "mouse", label: t.searchMonitorMouse },
              { value: "active", label: t.searchMonitorActive },
              { value: "primary", label: t.searchMonitorPrimary },
            ]}
            onChange={(monitor) => onChange({ monitor })}
          />
        </SubRow>
      </Card>
      {failed ? (
        <p className="error" role="alert">
          {t.searchActionError}
        </p>
      ) : null}
      {search.enabled ? (
        <Card title={t.searchGroupFiles}>
          <Row
            icon={<KindIcon kind="everything" />}
            label={t.searchEverything}
            hint={
              status
                ? status.everything
                  ? status.everythingVersion
                    ? `${t.searchEverythingConnected} · ${status.everythingVersion} · ${status.everythingDbBytes > 1048576 ? t.searchEverythingReady : t.searchEverythingIndexing}`
                    : t.searchEverythingConnected
                  : t.searchEverythingNotRunning
                : t.searchEverythingHint
            }
          >
            <Toggle
              label={t.searchEverything}
              checked={search.everything !== false}
              onChange={(everything) => onChange({ everything })}
            />
          </Row>
          {toggle(
            "everythingAutostart",
            t.searchEverythingAutostart,
            t.searchEverythingAutostartHint,
            "everything",
          )}
          {toggle("dockEntry", t.searchDockEntry, t.searchDockEntryHint, "dockEntry")}
          <Row label={t.searchRestoreCenter} hint={t.searchRestoreCenterHint}>
            <button
              type="button"
              className="push"
              onClick={() => onChange({ windowX: null, windowY: null })}
            >
              {t.searchRestoreCenter}
            </button>
          </Row>
        </Card>
      ) : null}
    </>
  );
}

