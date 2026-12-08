import { CodeSwitcher } from "@/components/CodeSwitcher";
import { RustCode } from "@/components/RustCode";

/** The same code in each style, with the site-wide style tabs. */
export function Styles({ builders, flutter, rn, label = "Code style" }: {
  builders: string;
  flutter: string;
  rn: string;
  label?: string;
}) {
  return (
    <div className="doc-styles">
      <CodeSwitcher
        label={label}
        panes={{
          builders: <RustCode code={builders} />,
          flutter: <RustCode code={flutter} />,
          rn: <RustCode code={rn} lang="rsx" />,
        }}
      />
    </div>
  );
}
