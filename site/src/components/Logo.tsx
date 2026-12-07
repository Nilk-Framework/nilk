import Link from "next/link";

/** The mark: a primary-coloured rounded square with a white N.
 *  Same shapes as public/brand/*.svg. */
export function Mark({ className }: { className?: string }) {
  return (
    <svg className={className} viewBox="0 0 128 128" aria-hidden="true">
      <rect width="128" height="128" rx="32" fill="var(--primary)" />
      <path
        d="M40 92V36l48 56V36"
        fill="none"
        stroke="#fff"
        strokeWidth="14"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export function Brand() {
  return (
    <Link className="brand" href="/" aria-label="Nilk home">
      <Mark className="brand-mark" />
      <span>nilk</span>
    </Link>
  );
}
