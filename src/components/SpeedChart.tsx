import { useMemo } from "react";

import type { SpeedSample } from "../types";
import { formatSpeed } from "../utils/format";

interface SpeedChartProps {
  history: SpeedSample[];
  gatewayEnabled: boolean;
  proxyBps: number;
  directBps: number;
  downBps: number;
  upBps: number;
}

const CHART_WIDTH = 720;
const CHART_HEIGHT = 152;
const PAD_TOP = 14;
const PAD_BOTTOM = 8;

/** 使用 Catmull-Rom 柔和三次贝塞尔平滑插值，生成极简苹果风格曲线 */
function buildSmoothPath(points: Array<{ x: number; y: number }>): string {
  if (points.length === 0) return "";
  if (points.length === 1) return `M ${points[0].x} ${points[0].y}`;

  let d = `M ${points[0].x.toFixed(2)} ${points[0].y.toFixed(2)}`;
  for (let i = 0; i < points.length - 1; i++) {
    const p0 = points[Math.max(0, i - 1)];
    const p1 = points[i];
    const p2 = points[i + 1];
    const p3 = points[Math.min(points.length - 1, i + 2)];

    const cp1x = p1.x + (p2.x - p0.x) / 6;
    const cp1y = Math.min(
      CHART_HEIGHT - PAD_BOTTOM,
      Math.max(PAD_TOP, p1.y + (p2.y - p0.y) / 6)
    );
    const cp2x = p2.x - (p3.x - p1.x) / 6;
    const cp2y = Math.min(
      CHART_HEIGHT - PAD_BOTTOM,
      Math.max(PAD_TOP, p2.y - (p3.y - p1.y) / 6)
    );

    d += ` C ${cp1x.toFixed(2)} ${cp1y.toFixed(2)}, ${cp2x.toFixed(2)} ${cp2y.toFixed(
      2
    )}, ${p2.x.toFixed(2)} ${p2.y.toFixed(2)}`;
  }
  return d;
}

export function SpeedChart({
  history,
  gatewayEnabled,
  proxyBps,
  directBps,
  downBps,
  upBps,
}: SpeedChartProps) {
  const { primaryLine, primaryArea, secondaryLine, secondaryArea, peakSpeed } =
    useMemo(() => {
      const samples =
        history.length >= 2
          ? history
          : [
              { timestamp: 0, proxyBps: 0, directBps: 0, downBps: 0, upBps: 0 },
              { timestamp: 1, proxyBps: 0, directBps: 0, downBps: 0, upBps: 0 },
            ];

      // 加速开启时对比「加速流量 vs 其他/直连流量」；加速关闭时直接展示本机「实时下载 vs 实时上传」
      const getPrimary = (s: SpeedSample) =>
        gatewayEnabled ? s.proxyBps : s.downBps;
      const getSecondary = (s: SpeedSample) =>
        gatewayEnabled ? s.directBps : s.upBps;

      const maxRaw = samples.reduce(
        (acc, s) => Math.max(acc, getPrimary(s), getSecondary(s)),
        0
      );
      const scaleMax = Math.max(maxRaw * 1.18, 65536);
      const usableH = CHART_HEIGHT - PAD_TOP - PAD_BOTTOM;
      const stepX = CHART_WIDTH / Math.max(1, samples.length - 1);

      const toPoint = (idx: number, val: number) => ({
        x: idx * stepX,
        y:
          CHART_HEIGHT -
          PAD_BOTTOM -
          (Math.min(val, scaleMax) / scaleMax) * usableH,
      });

      const primaryPts = samples.map((s, i) => toPoint(i, getPrimary(s)));
      const secondaryPts = samples.map((s, i) => toPoint(i, getSecondary(s)));

      const pLine = buildSmoothPath(primaryPts);
      const sLine = buildSmoothPath(secondaryPts);
      const base = CHART_HEIGHT - PAD_BOTTOM;

      return {
        primaryLine: pLine,
        primaryArea: `${pLine} L ${CHART_WIDTH} ${base} L 0 ${base} Z`,
        secondaryLine: sLine,
        secondaryArea: `${sLine} L ${CHART_WIDTH} ${base} L 0 ${base} Z`,
        peakSpeed: maxRaw,
      };
    }, [history, gatewayEnabled]);

  const primaryLabel = gatewayEnabled ? "代理流量" : "本机下载";
  const secondaryLabel = gatewayEnabled ? "其他/直连流量" : "本机上传";
  const primaryValue = gatewayEnabled ? proxyBps : downBps;
  const secondaryValue = gatewayEnabled ? directBps : upBps;

  return (
    <div className="hig-card p-4">
      <div className="flex items-center justify-between mb-2.5">
        <div>
          <h2 className="text-[15px] font-semibold text-ink">
            最近网速
          </h2>
          <p className="text-[12px] text-ink-secondary mt-0.5">
            {gatewayEnabled
              ? "对比代理和直接联网的流量"
              : "曲线越高，对应时段使用的流量越多"}
          </p>
        </div>
        <div className="flex items-center gap-5 text-[12px]">
          <div className="flex items-center gap-2">
            <span className="w-2.5 h-2.5 rounded-full bg-[var(--accent)]" />
            <span className="text-ink-secondary">{primaryLabel}</span>
            <span className="font-medium text-ink tabular-nums">
              {formatSpeed(primaryValue)}
            </span>
          </div>
          <div className="flex items-center gap-2">
            <span className="w-2.5 h-2.5 rounded-full bg-ink-secondary/45" />
            <span className="text-ink-secondary">{secondaryLabel}</span>
            <span className="font-medium text-ink tabular-nums">
              {formatSpeed(secondaryValue)}
            </span>
          </div>
        </div>
      </div>

      <div className="relative w-full h-[136px] rounded-control overflow-hidden bg-sidebar/45">
        <svg
          viewBox={`0 0 ${CHART_WIDTH} ${CHART_HEIGHT}`}
          preserveAspectRatio="none"
          className="w-full h-full block"
          aria-label="最近 60 秒实时网速趋势图"
        >
          <defs>
            <linearGradient id="wingatePrimaryFill" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="var(--accent)" stopOpacity="0.22" />
              <stop offset="100%" stopColor="var(--accent)" stopOpacity="0.01" />
            </linearGradient>
            <linearGradient
              id="wingateSecondaryFill"
              x1="0"
              y1="0"
              x2="0"
              y2="1"
            >
              <stop
                offset="0%"
                stopColor="var(--text-secondary)"
                stopOpacity="0.16"
              />
              <stop
                offset="100%"
                stopColor="var(--text-secondary)"
                stopOpacity="0.01"
              />
            </linearGradient>
          </defs>

          <path d={secondaryArea} fill="url(#wingateSecondaryFill)" />
          <path
            d={secondaryLine}
            fill="none"
            stroke="var(--text-secondary)"
            strokeOpacity="0.55"
            strokeWidth="1.75"
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
          />

          <path d={primaryArea} fill="url(#wingatePrimaryFill)" />
          <path
            d={primaryLine}
            fill="none"
            stroke="var(--accent)"
            strokeWidth="2"
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
          />
        </svg>

        <div className="absolute top-2.5 right-3 text-[12px] text-ink-secondary tabular-nums pointer-events-none">
          峰值 {formatSpeed(peakSpeed)}
        </div>
        <div className="absolute bottom-2 left-3 text-[12px] text-ink-secondary pointer-events-none">
          60 秒前
        </div>
        <div className="absolute bottom-2 right-3 text-[12px] text-ink-secondary pointer-events-none">
          现在
        </div>
      </div>
    </div>
  );
}
