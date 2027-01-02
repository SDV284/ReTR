interface IconProps {
  size?: number;
  className?: string;
}

export function IconFolder({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M2.2 4.2h4.2l1.2 1.4h6.2v6.6H2.2V4.2z" />
    </svg>
  );
}

export function IconBook({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M3 2h10v12H4.5A1.5 1.5 0 0 1 3 12.5zM3 12.5A1.5 1.5 0 0 1 4.5 11H13" />
    </svg>
  );
}

export function IconAlert({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M8 2.4l5.8 10.6H2.2L8 2.4z" />
      <line x1="8" y1="6.7" x2="8" y2="9.7" strokeLinecap="round" />
      <circle cx="8" cy="11.4" r="0.65" fill="currentColor" stroke="none" />
    </svg>
  );
}

export function IconHistory({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M3.2 8a4.8 4.8 0 1 0 1.4-3.4L2.6 6.4" />
      <path d="M2.6 3.5v2.9h2.9" />
      <path d="M8 5.2v3l2 1.2" />
    </svg>
  );
}

export function IconSync({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M13 8a5 5 0 0 1-8.7 3.3M3 8a5 5 0 0 1 8.7-3.3M11.5 2.5v2.7H8.8M4.5 13.5v-2.7h2.7" />
    </svg>
  );
}

export function IconExport({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" className={className} aria-hidden="true">
      <path d="M8 2v8M4.5 6.8 8 10.3l3.5-3.5M2 13.5h12" />
    </svg>
  );
}

export function IconUpdate({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" className={className} aria-hidden="true">
      <path d="M8 11V2.5M4.5 6 8 2.5 11.5 6M2.5 13.5h11" />
    </svg>
  );
}

export function IconSettings({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <circle cx="8" cy="8" r="2.1" />
      <path
        d="M6.8 2.2h2.4l.4 1.5c.4.1.8.3 1.2.5l1.4-.7 1.7 1.7-.7 1.4c.2.4.4.8.5 1.2l1.5.4v2.4l-1.5.4c-.1.4-.3.8-.5 1.2l.7 1.4-1.7 1.7-1.4-.7c-.4.2-.8.4-1.2.5l-.4 1.5H6.8l-.4-1.5c-.4-.1-.8-.3-1.2-.5l-1.4.7-1.7-1.7.7-1.4c-.2-.4-.4-.8-.5-1.2l-1.5-.4V6.8l1.5-.4c.1-.4.3-.8.5-1.2l-.7-1.4 1.7-1.7 1.4.7c.4-.2.8-.4 1.2-.5l.4-1.5z"
        transform="scale(0.84) translate(1.5,1.5)"
      />
    </svg>
  );
}

export function IconChevronDown({ size = 12, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M4.2 6.2L8 10l3.8-3.8" />
    </svg>
  );
}

export function IconSearch({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" className={className} aria-hidden="true">
      <circle cx="7.2" cy="7.2" r="4.4" />
      <path d="M10.5 10.5L13.6 13.6" />
    </svg>
  );
}

export function IconCheck({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M3.2 8.4l3.1 3.1 6.5-6.8" />
    </svg>
  );
}

export function IconDoubleCheck({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M1.8 8.4l2.7 2.8 5.4-5.7" />
      <path d="M6.4 8.4l2.7 2.8 5.1-5.7" />
    </svg>
  );
}

export function IconClose({ size = 12, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" className={className} aria-hidden="true">
      <path d="M4 4l8 8M12 4l-8 8" />
    </svg>
  );
}

export function IconMinimize({ size = 12, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" className={className} aria-hidden="true">
      <line x1="3.5" y1="8.5" x2="12.5" y2="8.5" />
    </svg>
  );
}

export function IconMaximize({ size = 12, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" className={className} aria-hidden="true">
      <rect x="3.8" y="3.8" width="8.4" height="8.4" rx="1" />
    </svg>
  );
}

export function IconStar({ size = 13, filled = false, className }: IconProps & { filled?: boolean }) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill={filled ? "currentColor" : "none"} stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M8 2.2l1.8 3.6 4 .6-2.9 2.8.7 4L8 11.3 4.4 13.2l.7-4-2.9-2.8 4-.6L8 2.2z" />
    </svg>
  );
}

export function IconPlus({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" className={className} aria-hidden="true">
      <path d="M8 3.2v9.6M3.2 8h9.6" />
    </svg>
  );
}

export function IconPencil({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M10.6 3.2l2.2 2.2-7.3 7.3-2.7.5.5-2.7z" />
    </svg>
  );
}

export function IconResume({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M5.7 3.2L2.8 6.1l2.9 2.9M3 6.1h6.2a3.5 3.5 0 0 1 0 7H6" />
    </svg>
  );
}

export function IconTrash({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M3 4.5h10M6 4.5V3h4v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5" />
    </svg>
  );
}

export function IconPanelRight({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" className={className} aria-hidden="true">
      <rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.4" />
      <line x1="9.8" y1="2.8" x2="9.8" y2="13.2" />
    </svg>
  );
}

export function IconPanelLeft({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" className={className} aria-hidden="true">
      <rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.2" />
      <line x1="6.2" y1="2.8" x2="6.2" y2="13.2" />
    </svg>
  );
}

export function IconChat({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M2.4 3h11.2v8.4H6.2L2.4 14V3z" />
    </svg>
  );
}

export function IconBranch({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M4.2 2.8v6.4a2 2 0 0 0 2 2h6.2" />
      <path d="M10 8.8l2.4 2.4L10 13.6" />
    </svg>
  );
}

export function IconFile({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M3.5 1.8h6l3 3v9.4h-9V1.8z" />
      <path d="M9.5 1.8v3h3" />
      <path d="M6 8.2h4M6 10.8h3.2" strokeLinecap="round" />
    </svg>
  );
}

export function IconSparkles({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M6.8 2.6c.5 3.9 1.7 5.2 5.2 5.8-3.5.6-4.7 1.8-5.2 5.8-.6-4-1.7-5.2-5.2-5.8 3.5-.6 4.6-1.9 5.2-5.8z" />
      <path d="M12.6 1.6v3.6M10.8 3.4h3.6" strokeLinecap="round" />
    </svg>
  );
}

export function IconCopy({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" className={className} aria-hidden="true">
      <rect x="6" y="6" width="7.6" height="7.6" />
      <path d="M3.8 10.2H2.4V2.4h7.8v1.4" />
    </svg>
  );
}

export function IconSend({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M8 13.2V2.8M3.6 7.2L8 2.8l4.4 4.4" />
    </svg>
  );
}

export function IconArrowRight({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M3 8h10M9.2 4.2L13 8l-3.8 3.8" />
    </svg>
  );
}

export function IconArrowLeft({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M13 8H3M6.8 4.2L3 8l3.8 3.8" />
    </svg>
  );
}

export function IconMore({ size = 13, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="currentColor" className={className} aria-hidden="true">
      <circle cx="3.5" cy="8" r="1.2" />
      <circle cx="8" cy="8" r="1.2" />
      <circle cx="12.5" cy="8" r="1.2" />
    </svg>
  );
}

export function IconLines({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" className={className} aria-hidden="true">
      <path d="M2.5 3.5h11M4 8h8M2.5 12.500h9.500" />
    </svg>
  );
}

export function IconMap({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" className={className} aria-hidden="true">
      <path d="M2.500 2.500h4.200v4.200H2.500zM9.300 2.500h4.200v4.200H9.300zM2.500 9.300h4.200v4.200H2.500zM9.300 9.300h4.200v4.200H9.300z" />
    </svg>
  );
}

export function IconExpand({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" className={className} aria-hidden="true">
      <path d="M9.500 2.500h4v4M13.500 2.500 9 7M6.500 13.500h-4v-4M2.500 13.500 7 9" />
    </svg>
  );
}

export function IconSubagents({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" className={className} aria-hidden="true">
      <path d="M3 1.500v11h5M3 5h5M8 3h5.500v4H8zM8 10.500h5.500v4H8z" />
    </svg>
  );
}

export function IconChevronLeft({ size = 12, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M9.8 4.2L6 8l3.8 3.8" />
    </svg>
  );
}

export function IconChevronRight({ size = 12, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M6.2 4.2L10 8l-3.8 3.8" />
    </svg>
  );
}

export function IconCollapse({ size = 14, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" className={className} aria-hidden="true">
      <path d="M13.500 2.500 9 7M9 3v4h4M2.500 13.500 7 9M7 13V9H3" />
    </svg>
  );
}
