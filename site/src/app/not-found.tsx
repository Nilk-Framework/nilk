import Link from "next/link";
import { Mark } from "@/components/Logo";

export const metadata = { title: "Page not found · Nilk" };

export default function NotFound() {
  return (
    <main className="not-found">
      <Mark className="not-found-mark" />
      <h1>Page not found</h1>
      <p>There’s nothing at this address.</p>
      <Link className="btn btn-primary" href="/">Back to nilk.dev</Link>
    </main>
  );
}
