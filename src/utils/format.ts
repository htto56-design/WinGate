import type { GatewayMode, ProxyNode } from "../types";

/** 格式化实时网速（字节/秒 -> 人类易读字符串） */
export function formatSpeed(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) {
    return "0 KB/s";
  }
  const kb = bytesPerSec / 1024;
  if (kb < 1024) {
    return `${kb < 10 ? kb.toFixed(1) : Math.round(kb)} KB/s`;
  }
  const mb = kb / 1024;
  if (mb < 1024) {
    return `${mb.toFixed(mb < 10 ? 2 : 1)} MB/s`;
  }
  const gb = mb / 1024;
  return `${gb.toFixed(2)} GB/s`;
}

/** 格式化累计流量（字节 -> MB / GB / TB） */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 MB";
  }
  const mb = bytes / (1024 * 1024);
  if (mb < 1) {
    return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  }
  if (mb < 1024) {
    return `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`;
  }
  const gb = mb / 1024;
  if (gb < 1024) {
    return `${gb.toFixed(gb < 10 ? 2 : 1)} GB`;
  }
  return `${(gb / 1024).toFixed(2)} TB`;
}

export interface LatencyPresentation {
  text: string;
  shortText: string;
  tone: "green" | "amber" | "red" | "neutral";
}

/** 将响应速度转化为带语义色和中文评价的通俗文案 */
export function formatLatency(
  latencyMs: number | null,
  tested: boolean
): LatencyPresentation {
  if (!tested && latencyMs === null) {
    return { text: "未测速", shortText: "未测速", tone: "neutral" };
  }
  if (latencyMs === null || latencyMs <= 0) {
    return { text: "超时", shortText: "超时", tone: "red" };
  }
  if (latencyMs <= 100) {
    return {
      text: `${latencyMs}ms · 极快`,
      shortText: `${latencyMs}ms`,
      tone: "green",
    };
  }
  if (latencyMs <= 250) {
    return {
      text: `${latencyMs}ms · 良好`,
      shortText: `${latencyMs}ms`,
      tone: "amber",
    };
  }
  return {
    text: `${latencyMs}ms · 偏慢`,
    shortText: `${latencyMs}ms`,
    tone: "amber",
  };
}

/** 格式化顶部模式中文名称 */
export function formatModeLabel(mode: GatewayMode): string {
  switch (mode) {
    case "smart":
      return "智能分流";
    case "global":
      return "全部加速";
    case "direct":
      return "暂停恢复直连";
  }
}

/** 格式化时间戳为友好日期 */
export function formatDateTime(unixSec: number): string {
  if (!unixSec) return "尚未更新";
  const d = new Date(unixSec * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getMonth() + 1}月${d.getDate()}日 ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 格式化为精确到秒的时间（HH:mm:ss） */
export function formatTimeWithSeconds(unixSec: number): string {
  if (!unixSec) return "--:--:--";
  const d = new Date(unixSec * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

/** 格式化为精确到秒的日期时间（M月D日 HH:mm:ss） */
export function formatDateTimeWithSeconds(unixSec: number): string {
  if (!unixSec) return "尚未更新";
  const d = new Date(unixSec * 1000);
  return `${d.getMonth() + 1}月${d.getDate()}日 ${formatTimeWithSeconds(unixSec)}`;
}

/** 格式化订阅到期时间与剩余天数 */
export function formatExpireInfo(expireSec: number | null): {
  label: string;
  expiringSoon: boolean;
} {
  if (!expireSec) {
    return { label: "长期有效 / 未标注到期时间", expiringSoon: false };
  }
  const nowSec = Math.floor(Date.now() / 1000);
  const daysLeft = Math.ceil((expireSec - nowSec) / 86400);
  const d = new Date(expireSec * 1000);
  const dateStr = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(
    d.getDate()
  ).padStart(2, "0")}`;

  if (daysLeft <= 0) {
    return { label: `已到期（${dateStr}）`, expiringSoon: true };
  }
  if (daysLeft <= 7) {
    return { label: `剩余 ${daysLeft} 天到期（${dateStr}）`, expiringSoon: true };
  }
  return { label: `有效期至 ${dateStr}（余 ${daysLeft} 天）`, expiringSoon: false };
}

export interface RegionGroup {
  regionCode: string;
  regionName: string;
  flag: string;
  nodes: ProxyNode[];
  bestLatencyMs: number | null;
}

/** 按国家/地区将线路分组，并优先排序常用地区 */
export function groupNodesByRegion(nodes: ProxyNode[]): RegionGroup[] {
  const order = ["HK", "TW", "JP", "SG", "US", "KR", "GB", "DE", "CA", "AU"];
  const map = new Map<string, RegionGroup>();

  for (const node of nodes) {
    let grp = map.get(node.regionCode);
    if (!grp) {
      grp = {
        regionCode: node.regionCode,
        regionName: node.regionName,
        flag: node.flag,
        nodes: [],
        bestLatencyMs: null,
      };
      map.set(node.regionCode, grp);
    }
    grp.nodes.push(node);
    if (
      node.latencyMs !== null &&
      (grp.bestLatencyMs === null || node.latencyMs < grp.bestLatencyMs)
    ) {
      grp.bestLatencyMs = node.latencyMs;
    }
  }

  return Array.from(map.values()).sort((a, b) => {
    const ia = order.indexOf(a.regionCode);
    const ib = order.indexOf(b.regionCode);
    if (ia !== -1 && ib !== -1) return ia - ib;
    if (ia !== -1) return -1;
    if (ib !== -1) return 1;
    if (a.regionCode === "OTHER") return 1;
    if (b.regionCode === "OTHER") return -1;
    return a.regionName.localeCompare(b.regionName, "zh-CN");
  });
}

/** 翻译特殊内置选项为普通人易懂的名称 */
export function formatOptionDisplay(opt: string): string {
  if (opt === "DIRECT") return "国内直连";
  if (opt === "REJECT") return "暂停联网";
  return opt;
}
