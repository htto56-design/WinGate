import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type DragEvent,
  type FormEvent,
} from "react";
import jsQR from "jsqr";
import {
  Camera,
  CheckCircle2,
  ClipboardPaste,
  Image as ImageIcon,
  Link2,
  Loader2,
  QrCode,
  Upload,
  X,
} from "lucide-react";

import { readClipboardSafe } from "../api/tauri";
import { useAppStore } from "../stores/useAppStore";

type ModalTab = "link" | "qr";

/** 将图片 Blob/File 离线解码为二维码字符串 */
async function decodeQrFromImageBlob(blob: Blob): Promise<string | null> {
  const bitmapUrl = URL.createObjectURL(blob);
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = () => reject(new Error("图片加载失败"));
      el.src = bitmapUrl;
    });

    const maxSide = 1400;
    const scale = Math.min(1, maxSide / Math.max(img.width, img.height));
    const width = Math.max(1, Math.round(img.width * scale));
    const height = Math.max(1, Math.round(img.height * scale));

    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx) return null;

    ctx.drawImage(img, 0, 0, width, height);
    const imgData = ctx.getImageData(0, 0, width, height);
    const code = jsQR(imgData.data, width, height, {
      inversionAttempts: "attemptBoth",
    });
    return code?.data?.trim() || null;
  } finally {
    URL.revokeObjectURL(bitmapUrl);
  }
}

function suggestNameFromPayload(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) {
    try {
      return new URL(trimmed).hostname.replace(/^www\./, "");
    } catch {
      return "";
    }
  }
  const hashIdx = trimmed.indexOf("#");
  if (hashIdx !== -1 && hashIdx + 1 < trimmed.length) {
    try {
      return decodeURIComponent(trimmed.slice(hashIdx + 1)).trim();
    } catch {
      return trimmed.slice(hashIdx + 1).trim();
    }
  }
  return "";
}

function isSupportedPayload(text: string): boolean {
  const lower = text.trim().toLowerCase();
  return (
    lower.startsWith("http://") ||
    lower.startsWith("https://") ||
    lower.startsWith("sub://") ||
    lower.startsWith("ss://") ||
    lower.startsWith("vmess://") ||
    lower.startsWith("vless://") ||
    lower.startsWith("trojan://") ||
    lower.startsWith("hysteria2://") ||
    lower.startsWith("hy2://")
  );
}

export function SubscriptionModal() {
  const open = useAppStore((s) => s.subModalOpen);
  const initialTab = useAppStore((s) => s.subModalInitialTab);
  const setOpen = useAppStore((s) => s.setSubModalOpen);
  const importing = useAppStore((s) => s.loading.importingSub);
  const importSubscription = useAppStore((s) => s.importSubscription);
  const pushToast = useAppStore((s) => s.pushToast);

  const [tab, setTab] = useState<ModalTab>("link");

  useEffect(() => {
    if (open) {
      setTab(initialTab);
    }
  }, [open, initialTab]);
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [qrDetected, setQrDetected] = useState(false);
  const [decodingImage, setDecodingImage] = useState(false);
  const [cameraActive, setCameraActive] = useState(false);
  const [cameraError, setCameraError] = useState<string | null>(null);
  const [dragOver, setDragOver] = useState(false);

  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const streamRef = useRef<MediaStream | null>(null);
  const scanTimerRef = useRef<number | null>(null);

  const stopCamera = useCallback(() => {
    if (scanTimerRef.current !== null) {
      window.clearInterval(scanTimerRef.current);
      scanTimerRef.current = null;
    }
    if (streamRef.current) {
      streamRef.current.getTracks().forEach((t) => t.stop());
      streamRef.current = null;
    }
    if (videoRef.current) {
      videoRef.current.srcObject = null;
    }
    setCameraActive(false);
  }, []);

  const applyDecodedQr = useCallback(
    (payload: string) => {
      stopCamera();
      setUrl(payload);
      setQrDetected(true);
      const suggested = suggestNameFromPayload(payload);
      if (suggested && !name.trim()) {
        setName(suggested);
      }
      setTab("link");
      pushToast("success", "二维码识别成功，点击「校验并导入」即可使用");
    },
    [name, pushToast, stopCamera]
  );

  // 关闭弹窗或切换页签时自动关闭摄像头，释放设备占用
  useEffect(() => {
    if (!open || tab !== "qr") {
      stopCamera();
    }
    if (!open) {
      setCameraError(null);
      setQrDetected(false);
    }
    return () => {
      stopCamera();
    };
  }, [open, tab, stopCamera]);

  // 在扫码页签下支持直接按 Ctrl+V 粘贴二维码截图
  useEffect(() => {
    if (!open || tab !== "qr") return;
    const onPaste = async (e: ClipboardEvent) => {
      const items = e.clipboardData?.items;
      if (!items) return;
      for (let i = 0; i < items.length; i++) {
        if (items[i].type.startsWith("image/")) {
          const blob = items[i].getAsFile();
          if (blob) {
            e.preventDefault();
            setDecodingImage(true);
            try {
              const decoded = await decodeQrFromImageBlob(blob);
              if (decoded) {
                applyDecodedQr(decoded);
              } else {
                pushToast("warning", "未能从这张截图中识别出二维码，请放大截取完整二维码后重试");
              }
            } finally {
              setDecodingImage(false);
            }
          }
          return;
        }
      }
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [open, tab, applyDecodedQr, pushToast]);

  const startCameraScan = async () => {
    setCameraError(null);
    if (!navigator.mediaDevices?.getUserMedia) {
      setCameraError("当前电脑未检测到可用摄像头，请改用「选择二维码图片」或粘贴截图扫码。");
      return;
    }
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        video: { facingMode: "environment", width: { ideal: 960 }, height: { ideal: 640 } },
        audio: false,
      });
      streamRef.current = stream;
      setCameraActive(true);

      // 等待 video 元素挂载并播放
      window.setTimeout(() => {
        const video = videoRef.current;
        if (!video) return;
        video.srcObject = stream;
        void video.play();

        const canvas = document.createElement("canvas");
        const ctx = canvas.getContext("2d", { willReadFrequently: true });

        scanTimerRef.current = window.setInterval(() => {
          if (!videoRef.current || !ctx) return;
          const vw = videoRef.current.videoWidth;
          const vh = videoRef.current.videoHeight;
          if (vw <= 0 || vh <= 0) return;

          canvas.width = vw;
          canvas.height = vh;
          ctx.drawImage(videoRef.current, 0, 0, vw, vh);
          const imgData = ctx.getImageData(0, 0, vw, vh);
          const result = jsQR(imgData.data, vw, vh, {
            inversionAttempts: "dontInvert",
          });
          if (result?.data?.trim()) {
            applyDecodedQr(result.data.trim());
          }
        }, 180);
      }, 80);
    } catch {
      stopCamera();
      setCameraError("无法打开摄像头（可能未连接摄像头或未授予权限），可直接选择二维码图片或按 Ctrl+V 粘贴截图识别。");
    }
  };

  const handleImageFile = async (file: File) => {
    setDecodingImage(true);
    try {
      const decoded = await decodeQrFromImageBlob(file);
      if (decoded) {
        applyDecodedQr(decoded);
      } else {
        pushToast("warning", "图片中未识别到有效二维码，请确认画面清晰且完整");
      }
    } catch {
      pushToast("error", "读取图片失败，请选择常见 PNG/JPG 格式图片");
    } finally {
      setDecodingImage(false);
    }
  };

  const handlePasteClipboardImage = async () => {
    setDecodingImage(true);
    try {
      if (navigator.clipboard?.read) {
        const items = await navigator.clipboard.read();
        for (const item of items) {
          const imgType = item.types.find((t) => t.startsWith("image/"));
          if (imgType) {
            const blob = await item.getType(imgType);
            const decoded = await decodeQrFromImageBlob(blob);
            if (decoded) {
              applyDecodedQr(decoded);
              return;
            }
            pushToast("warning", "剪贴板图片中未识别到二维码");
            return;
          }
        }
      }
      pushToast("info", "剪贴板里暂无图片，请先用截图工具（Win+Shift+S）截下二维码再点这里");
    } catch {
      pushToast("info", "请直接在本窗口按 Ctrl+V 粘贴二维码截图，或选择本地图片文件");
    } finally {
      setDecodingImage(false);
    }
  };

  const handleDrop = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setDragOver(false);
    const file = e.dataTransfer.files?.[0];
    if (file && file.type.startsWith("image/")) {
      void handleImageFile(file);
    } else {
      pushToast("warning", "请拖入二维码图片文件（PNG / JPG）");
    }
  };

  const handlePasteClipboardText = async () => {
    const text = (await readClipboardSafe()).trim();
    if (!text) {
      pushToast("info", "剪贴板里还没有内容");
      return;
    }
    if (isSupportedPayload(text)) {
      setUrl(text);
      const suggested = suggestNameFromPayload(text);
      if (suggested && !name.trim()) {
        setName(suggested);
      }
      pushToast("success", "已自动识别剪贴板中的订阅或节点链接");
    } else {
      pushToast("warning", "剪贴板内容不是有效的订阅链接或节点分享链接");
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!url.trim()) {
      pushToast("warning", "请先粘贴订阅链接或扫描二维码");
      return;
    }
    const ok = await importSubscription(name.trim(), url.trim());
    if (ok) {
      setName("");
      setUrl("");
      setQrDetected(false);
      setTab("link");
    }
  };

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/35 backdrop-blur-[2px] p-4"
      onClick={() => !importing && setOpen(false)}
    >
      <div
        className="w-full max-w-[480px] rounded-card bg-surface border border-hairline shadow-[var(--shadow-popover)] p-6"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between mb-4">
          <div className="flex items-center gap-2">
            {tab === "qr" ? (
              <QrCode className="w-4 h-4 text-[var(--accent)]" strokeWidth={1.75} />
            ) : (
              <Link2 className="w-4 h-4 text-[var(--accent)]" strokeWidth={1.75} />
            )}
            <h3 className="text-[16px] font-semibold text-ink">添加订阅配置</h3>
          </div>
          <button
            type="button"
            disabled={importing}
            onClick={() => setOpen(false)}
            className="w-7 h-7 rounded-control flex items-center justify-center text-ink-secondary hover:bg-surface-hover transition-colors"
            aria-label="关闭弹窗"
          >
            <X className="w-4 h-4" strokeWidth={1.75} />
          </button>
        </div>

        {/* Apple 风格二选一分段切换：粘贴链接 | 扫描二维码 */}
        <div className="grid grid-cols-2 p-0.5 rounded-control bg-[var(--bg-control)] border border-hairline/60 mb-4">
          <button
            type="button"
            onClick={() => setTab("link")}
            className={`py-1.5 rounded-[6px] text-[13px] font-medium inline-flex items-center justify-center gap-1.5 transition-all ${
              tab === "link"
                ? "bg-surface text-ink shadow-[0_1px_2px_rgba(0,0,0,0.08)]"
                : "text-ink-secondary hover:text-ink"
            }`}
          >
            <Link2 className="w-3.5 h-3.5" strokeWidth={1.75} />
            粘贴链接
          </button>
          <button
            type="button"
            onClick={() => setTab("qr")}
            className={`py-1.5 rounded-[6px] text-[13px] font-medium inline-flex items-center justify-center gap-1.5 transition-all ${
              tab === "qr"
                ? "bg-surface text-ink shadow-[0_1px_2px_rgba(0,0,0,0.08)]"
                : "text-ink-secondary hover:text-ink"
            }`}
          >
            <QrCode className="w-3.5 h-3.5" strokeWidth={1.75} />
            扫描二维码
          </button>
        </div>

        {tab === "qr" ? (
          <div className="space-y-4">
            {cameraActive ? (
              <div className="relative rounded-card overflow-hidden bg-black aspect-[4/3] border border-hairline">
                <video
                  ref={videoRef}
                  playsInline
                  muted
                  className="w-full h-full object-cover"
                />
                {/* 克制的苹果风格扫码取景框 */}
                <div className="absolute inset-0 flex items-center justify-center pointer-events-none">
                  <div className="w-[180px] h-[180px] rounded-card border-2 border-white/85 shadow-[0_0_0_9999px_rgba(0,0,0,0.38)]" />
                </div>
                <div className="absolute bottom-3 inset-x-0 flex items-center justify-center gap-2">
                  <span className="px-3 py-1 rounded-pill bg-black/65 text-white text-[12px]">
                    请将手机或屏幕上的二维码对准取景框
                  </span>
                  <button
                    type="button"
                    onClick={stopCamera}
                    className="px-3 py-1 rounded-pill bg-white/90 text-[#1D1D1F] text-[12px] font-medium hover:bg-white"
                  >
                    关闭镜头
                  </button>
                </div>
              </div>
            ) : (
              <div
                onDragOver={(e) => {
                  e.preventDefault();
                  setDragOver(true);
                }}
                onDragLeave={() => setDragOver(false)}
                onDrop={handleDrop}
                className={`rounded-card border-2 border-dashed p-6 text-center space-y-3 transition-colors ${
                  dragOver
                    ? "border-[var(--accent)] bg-[var(--accent-soft)]"
                    : "border-hairline bg-sidebar/55"
                }`}
              >
                <div className="w-11 h-11 rounded-card bg-surface border border-hairline mx-auto flex items-center justify-center text-[var(--accent)]">
                  {decodingImage ? (
                    <Loader2 className="w-5 h-5 animate-spin" />
                  ) : (
                    <QrCode className="w-5 h-5" strokeWidth={1.5} />
                  )}
                </div>
                <div className="space-y-1">
                  <div className="text-[14px] font-medium text-ink">
                    {decodingImage
                      ? "正在识别二维码..."
                      : "拖入二维码图片，或直接按 Ctrl+V 粘贴截图"}
                  </div>
                  <p className="text-[12px] text-ink-secondary">
                    支持订阅链接二维码以及常见单节点二维码，全部在本地离线识别
                  </p>
                </div>

                <div className="flex items-center justify-center gap-2 flex-wrap pt-1">
                  <button
                    type="button"
                    onClick={() => void startCameraScan()}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white text-[13px] font-medium transition-colors"
                  >
                    <Camera className="w-3.5 h-3.5" strokeWidth={1.75} />
                    摄像头扫码
                  </button>
                  <button
                    type="button"
                    onClick={() => fileInputRef.current?.click()}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover text-ink text-[13px] transition-colors"
                  >
                    <Upload className="w-3.5 h-3.5 text-ink-secondary" strokeWidth={1.5} />
                    选择二维码图片
                  </button>
                  <button
                    type="button"
                    onClick={() => void handlePasteClipboardImage()}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover text-ink text-[13px] transition-colors"
                  >
                    <ImageIcon className="w-3.5 h-3.5 text-ink-secondary" strokeWidth={1.5} />
                    识别剪贴板截图
                  </button>
                </div>

                <input
                  ref={fileInputRef}
                  type="file"
                  accept="image/*"
                  className="hidden"
                  onChange={(e) => {
                    const file = e.target.files?.[0];
                    if (file) void handleImageFile(file);
                    e.target.value = "";
                  }}
                />
              </div>
            )}

            {cameraError && (
              <div className="px-3 py-2 rounded-control bg-[var(--status-amber-soft)] text-[var(--status-amber)] text-[12px] leading-relaxed">
                {cameraError}
              </div>
            )}

            <div className="flex items-center justify-end pt-1">
              <button
                type="button"
                onClick={() => setOpen(false)}
                className="px-4 py-2 rounded-control border border-hairline text-[14px] text-ink hover:bg-surface-hover transition-colors"
              >
                取消
              </button>
            </div>
          </div>
        ) : (
          <form onSubmit={handleSubmit} className="space-y-4">
            <p className="text-[13px] text-ink-secondary leading-relaxed">
              粘贴服务商提供的订阅链接、单节点分享链接，或切换到「扫描二维码」导入。导入前会自动校验内容安全，不会破坏原有线路。
            </p>

            {qrDetected && (
              <div className="flex items-center gap-2 px-3 py-2 rounded-control bg-[var(--status-green-soft)] text-[var(--status-green)] text-[12px] font-medium">
                <CheckCircle2 className="w-4 h-4 shrink-0" strokeWidth={1.75} />
                <span>已从二维码识别内容，确认无误后点下方「校验并导入」即可</span>
              </div>
            )}

            <div>
              <div className="flex items-center justify-between mb-1.5">
                <label className="text-[13px] font-medium text-ink">
                  订阅或节点链接
                </label>
                <button
                  type="button"
                  onClick={handlePasteClipboardText}
                  className="inline-flex items-center gap-1 text-[12px] text-[var(--accent)] hover:underline"
                >
                  <ClipboardPaste className="w-3.5 h-3.5" strokeWidth={1.5} />
                  从剪贴板识别粘贴
                </button>
              </div>
              <input
                type="text"
                value={url}
                onChange={(e) => {
                  setUrl(e.target.value);
                  setQrDetected(false);
                }}
                placeholder="https://... 或扫码得到的节点链接"
                autoFocus
                className="w-full px-3 py-2 rounded-control bg-canvas border border-hairline text-[14px] text-ink placeholder:text-ink-secondary/60 focus:outline-none focus:border-[var(--accent)] transition-colors"
              />
            </div>

            <div>
              <label className="block text-[13px] font-medium text-ink mb-1.5">
                自定义名称（可选）
              </label>
              <input
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="例如：家庭主力线路"
                className="w-full px-3 py-2 rounded-control bg-canvas border border-hairline text-[14px] text-ink placeholder:text-ink-secondary/60 focus:outline-none focus:border-[var(--accent)] transition-colors"
              />
            </div>

            <div className="flex items-center justify-end gap-2.5 pt-2">
              <button
                type="button"
                disabled={importing}
                onClick={() => setOpen(false)}
                className="px-4 py-2 rounded-control border border-hairline text-[14px] text-ink hover:bg-surface-hover transition-colors"
              >
                取消
              </button>
              <button
                type="submit"
                disabled={importing || !url.trim()}
                className="inline-flex items-center gap-2 px-4 py-2 rounded-control bg-[var(--accent)] hover:bg-[var(--accent-hover)] disabled:opacity-50 text-white text-[14px] font-medium transition-colors"
              >
                {importing && <Loader2 className="w-4 h-4 animate-spin" />}
                {importing ? "正在校验导入..." : "校验并导入"}
              </button>
            </div>
          </form>
        )}
      </div>
    </div>
  );
}
