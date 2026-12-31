import { useEffect, useRef, useState } from "react";
import { Card, Row, SubRow, Select, Toggle } from "./controls";
import {
  applyWallpaper,
  deleteWallpaper,
  importWallpaper,
  listWallpapers,
  loadWallpaperSlideshow,
  setWallpaperSlideshow,
  loadWallpaperPreview,
  type WallpaperItem,
  type WallpaperSlideshow,
  type WallpaperProgress,
} from "./config";

/**
 * Local wallpaper gallery: pictures the user imported into data/wallpapers.
 * Nothing is downloaded; clicking a picture sets it as the desktop wallpaper.
 */
export function WallpaperGallery({
  onApplied,
}: {
  onApplied: (preview: string) => void;
}) {
  const [items, setItems] = useState<WallpaperItem[]>([]);
  const [pending, setPending] = useState<string | null>(null);
  const [error, setError] = useState<string>();
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [slideshow, setSlideshow] = useState<WallpaperSlideshow>();
  const [changing, setChanging] = useState(false);
  const [slideshowError, setSlideshowError] = useState<string>();
  const [emptyNotice, setEmptyNotice] = useState(false);
  const [progress, setProgress] = useState<WallpaperProgress>();
  const retryChange = useRef<{ enabled: boolean; minutes: number } | null>(
    null,
  );
  const busy = useRef(false);
  const listLoaded = useRef(false);
  const revision = useRef(0);
  const mounted = useRef(true);
  const reload = useRef<() => void>(() => {});

  useEffect(() => {
    let alive = true;
    mounted.current = true;
    const refresh = () => {
      if (busy.current) return;
      const current = ++revision.current;
      listWallpapers()
        .then((list) => {
          if (alive && revision.current === current) {
            listLoaded.current = true;
            setItems(list);
          }
        })
        .catch(() => {
          /* A failed list read must not prevent importing or choosing. */
        });
      loadWallpaperSlideshow()
        .then((state) => {
          if (alive && revision.current === current) {
            setSlideshow(state);
            setSlideshowError(undefined);
            retryChange.current = null;
          }
        })
        .catch((error) => {
          if (alive && revision.current === current) {
            setSlideshow(undefined);
            setSlideshowError(String(error));
          }
        });
    };
    reload.current = refresh;
    refresh();
    // Read only on entry/focus, never poll or overwrite a change made in Windows.
    window.addEventListener("focus", refresh);
    return () => {
      alive = false;
      mounted.current = false;
      window.removeEventListener("focus", refresh);
    };
  }, []);

  const choose = async (item: WallpaperItem) => {
    if (busy.current) return;
    busy.current = true;
    revision.current += 1;
    setPending(item.name);
    setError(undefined);
    setConfirmDelete(null);
    try {
      await applyWallpaper(item.name);
      if (item.preview) onApplied(item.preview);
      if (mounted.current)
        setItems((list) =>
          list.map((entry) => ({
            ...entry,
            current: entry.name === item.name,
          })),
        );
      try {
        const state = await loadWallpaperSlideshow();
        if (mounted.current) {
          setSlideshow(state);
          setSlideshowError(undefined);
          retryChange.current = null;
        }
      } catch (error) {
        if (mounted.current) {
          setSlideshow(undefined);
          setSlideshowError(String(error));
          retryChange.current = null;
        }
      }
    } catch {
      if (mounted.current) setError("设置壁纸失败，请重试。");
    } finally {
      busy.current = false;
      if (mounted.current) setPending(null);
    }
  };

  const importImage = async () => {
    if (busy.current) return;
    busy.current = true;
    revision.current += 1;
    setError(undefined);
    try {
      const list = await importWallpaper();
      if (mounted.current) {
        listLoaded.current = true;
        setItems(list);
        if (list.length > 0) setEmptyNotice(false);
      }
    } catch (error) {
      if (mounted.current) setError(String(error));
    } finally {
      busy.current = false;
    }
  };

  const remove = async (name: string) => {
    if (busy.current) return;
    busy.current = true;
    revision.current += 1;
    setError(undefined);
    try {
      const list = await deleteWallpaper(name);
      if (mounted.current) {
        listLoaded.current = true;
        setItems(list);
        setConfirmDelete(null);
      }
    } catch {
      if (mounted.current) setError("删除壁纸失败，请重试。");
    } finally {
      busy.current = false;
    }
  };

  const changeSlideshow = async (enabled: boolean, minutes: number) => {
    if (enabled && listLoaded.current && items.length === 0) {
      setEmptyNotice(true);
      setSlideshowError(undefined);
      retryChange.current = null;
      return;
    }
    if (busy.current) return;
    busy.current = true;
    const current = ++revision.current;
    setChanging(true);
    setSlideshowError(undefined);
    setProgress(undefined);
    retryChange.current = null;
    try {
      const state = await setWallpaperSlideshow(enabled, minutes, (value) => {
        if (mounted.current && busy.current && revision.current === current)
          setProgress(value);
      });
      if (mounted.current) setSlideshow(state);
    } catch (error) {
      // A system call can partially succeed. Re-read rather than guessing state.
      let applied = false;
      try {
        const state = await loadWallpaperSlideshow();
        if (mounted.current) setSlideshow(state);
        applied =
          state.enabled === enabled &&
          (!enabled || state.intervalMinutes === minutes);
      } catch {
        if (mounted.current) setSlideshow(undefined);
      }
      if (mounted.current && !applied) {
        setSlideshowError(String(error));
        retryChange.current = { enabled, minutes };
      }
    } finally {
      busy.current = false;
      if (mounted.current) setChanging(false);
    }
    // Auxiliary gallery reads cannot turn a confirmed Windows change into an
    // activation failure. Guard late results against a newer user operation.
    const list = await listWallpapers().catch(() => null);
    if (mounted.current && revision.current === current && list) {
      listLoaded.current = true;
      setItems(list);
    }
    const preview = await loadWallpaperPreview();
    if (mounted.current && revision.current === current && preview)
      onApplied(preview);
  };

  const intervals = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
  const minutes = slideshow?.intervalMinutes ?? 4;
  const supportedInterval = intervals.includes(minutes);
  const options = intervals.map((value) => ({
    value: String(value),
    label: `${value} 分钟`,
  }));
  const locked = changing || pending !== null;

  return (
    <Card title="壁纸">
      <Row
        label="自动轮换壁纸"
        hint="用导入的壁纸轮换，关掉 Muelle 也照常轮换。"
      >
        <Toggle
          label="自动轮换壁纸"
          checked={slideshow?.enabled}
          disabled={locked}
          onChange={(enabled) =>
            void changeSlideshow(enabled, supportedInterval ? minutes : 4)
          }
        />
      </Row>
      <SubRow open={slideshow?.enabled ?? false} label="轮换间隔">
        <Select
          label="轮换间隔"
          value={supportedInterval ? String(minutes) : ""}
          options={options}
          placeholder={supportedInterval ? undefined : "—"}
          disabled={locked}
          onChange={(value) => void changeSlideshow(true, Number(value))}
        />
      </SubRow>
      {emptyNotice ? (
        <p className="wallpaper-status" role="status">
          目前无壁纸，导入壁纸后才能打开
        </p>
      ) : null}
      {changing || slideshowError ? (
        <div
          className="wallpaper-status"
          role={slideshowError ? "alert" : "status"}
        >
          {slideshowError
            ? "自动轮换设置失败，请重试。"
            : "正在准备轮换…"}
          {changing && progress ? (
            <span>
              {" "}
              {progress.completed}/{progress.total}
            </span>
          ) : null}
          {slideshowError ? (
            <>
              <button
                type="button"
                className="push"
                disabled={locked}
                onClick={() => {
                  const request = retryChange.current;
                  if (request)
                    void changeSlideshow(request.enabled, request.minutes);
                  else reload.current();
                }}
              >
                重试
              </button>
              <details>
                <summary>错误详情</summary>
                <span>{slideshowError}</span>
              </details>
            </>
          ) : null}
        </div>
      ) : null}
      <Row
        label="本地壁纸"
        hint="导入的图片存在 data/wallpapers，点一张设为桌面壁纸。"
      >
        <button
          type="button"
          className="push"
          disabled={locked}
          onClick={() => importImage()}
        >
          导入壁纸
        </button>
      </Row>
      {items.length === 0 ? (
        <p className="wallpaper-status">
          还没有导入的壁纸，点导入壁纸选一张图片
        </p>
      ) : (
        <div className="wallpaper-grid">
          {items.map((item) => (
            <div className="wallpaper-item" key={item.name}>
              <button
                type="button"
                className="wallpaper-choice"
                data-wallpaper-name={item.name}
                title={item.name}
                aria-label={`把 ${item.name} 设为桌面壁纸`}
                aria-pressed={item.current}
                aria-busy={pending === item.name || undefined}
                disabled={locked}
                onClick={() => choose(item)}
              >
                <span className="wallpaper-image">
                  {item.preview ? (
                    <img
                      src={item.preview}
                      loading="lazy"
                      decoding="async"
                      alt=""
                    />
                  ) : null}
                  {pending === item.name ? (
                    <span className="wallpaper-pending" aria-hidden="true" />
                  ) : null}
                  {item.current ? (
                    <span className="wallpaper-check" aria-hidden="true">
                      <svg
                        viewBox="0 0 16 16"
                        fill="none"
                        stroke="currentColor"
                        strokeWidth="2"
                      >
                        <path d="m4 8 2.5 2.5L12 5" />
                      </svg>
                    </span>
                  ) : null}
                </span>
                <span className="wallpaper-filename">{item.name}</span>
              </button>
              {confirmDelete === item.name ? (
                <button
                  type="button"
                  className="wallpaper-delete wallpaper-delete-confirm"
                  disabled={locked}
                  onClick={() => remove(item.name)}
                >
                  确认删除
                </button>
              ) : (
                <button
                  type="button"
                  className="wallpaper-delete"
                  aria-label={`删除 ${item.name}`}
                  title="删除这张壁纸"
                  disabled={locked}
                  onClick={() => setConfirmDelete(item.name)}
                >
                  ×
                </button>
              )}
            </div>
          ))}
        </div>
      )}
      {pending !== null || error ? (
        <p className="wallpaper-status" role={error ? "alert" : "status"}>
          {error ?? "正在设置壁纸…"}
        </p>
      ) : null}
    </Card>
  );
}
