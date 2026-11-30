import type { ReactNode } from "react";

interface StatusPillProps {
  tone: "green" | "amber" | "red" | "blue" | "neutral";
  children: ReactNode;
  dot?: boolean;
  className?: string;
}

const toneClasses: Record<StatusPillProps["tone"], string> = {
  green: "bg-[var(--status-green-soft)] text-[var(--status-green)]",
  amber: "bg-[var(--status-amber-soft)] text-[var(--status-amber)]",
  red: "bg-[var(--status-red-soft)] text-[var(--status-red)]",
  blue: "bg-[var(--accent-soft)] text-[var(--accent)]",
  neutral: "bg-sidebar text-ink-secondary border border-hairline",
};

const dotClasses: Record<StatusPillProps["tone"], string> = {
  green: "bg-[var(--status-green)]",
  amber: "bg-[var(--status-amber)]",
  red: "bg-[var(--status-red)]",
  blue: "bg-[var(--accent)]",
  neutral: "bg-ink-secondary",
};

export function StatusPill({
  tone,
  children,
  dot = false,
  className = "",
}: StatusPillProps) {
  return (
    <span
      className={`inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-pill text-[12px] font-medium whitespace-nowrap ${toneClasses[tone]} ${className}`}
    >
      {dot && <span className={`w-1.5 h-1.5 rounded-full ${dotClasses[tone]}`} />}
      {children}
    </span>
  );
}
