interface ToggleSwitchProps {
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  ariaLabel?: string;
}

/** Apple HIG 风格胶囊开关 */
export function ToggleSwitch({
  checked,
  onChange,
  disabled = false,
  ariaLabel,
}: ToggleSwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`w-[42px] h-[24px] rounded-pill p-0.5 transition-colors duration-150 shrink-0 cursor-pointer disabled:opacity-50 ${
        checked ? "bg-[var(--status-green)]" : "bg-[var(--bg-control)]"
      }`}
    >
      <span
        className={`block w-[20px] h-[20px] rounded-full bg-white shadow transition-transform duration-150 ${
          checked ? "translate-x-[18px]" : "translate-x-0"
        }`}
      />
    </button>
  );
}
