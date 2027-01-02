import { Link } from "wouter";
import { t } from "../strings/en";

/** Leads to the text that takes a project along to a web chat (spec §8.7). */
export function PackLink({ project, name }: { project: number; name: string }) {
  return (
    <p>
      <Link
        href={`/projects/${project}/pack`}
        className="text-teal-strong underline"
        aria-label={t.outside.pack.linkLabel(name)}
      >
        {t.outside.pack.link}
      </Link>
    </p>
  );
}
