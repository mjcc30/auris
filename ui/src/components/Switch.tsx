

export function Switch({ checked, onChange, label, className, title }: { checked: boolean; onChange: (v: boolean) => void; label?: string; className?: string; title?: string }) {
  return (
    <button className={`switch ${checked ? "on" : ""} ${className ?? ""}`} role="switch" aria-checked={checked} aria-label={label} title={title}
      onClick={(e) => { e.stopPropagation(); onChange(!checked); }}>
      <span className="knob" />
    </button>
  );
}

