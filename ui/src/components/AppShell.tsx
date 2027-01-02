import {
  ClipboardList,
  FolderOpen,
  House,
  Info,
  List,
  MessageCircle,
  Monitor,
  Moon,
  Settings,
  Sparkles,
  Sun,
} from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { Link, useRoute } from "wouter";
import { ASK_BUTTON, useAskDrawer } from "../lib/askDrawer";
import { cn } from "../lib/cn";
import { setThemeChoice, type ThemeChoice, themeChoice } from "../lib/theme";
import { GraceGlyph } from "../mascot/GraceGlyph";
import { t } from "../strings/en";
import { AskDrawer } from "./AskDrawer";
import { TrayNote } from "./TrayNote";

function NavLink({
  href,
  also = href,
  icon: Icon,
  children,
}: {
  href: string;
  /** Where else its pages are. */
  also?: string;
  icon: typeof List;
  children: ReactNode;
}) {
  const [here] = useRoute(`${href}/*?`);
  const [there] = useRoute(`${also}/*?`);
  const active = here || there;
  return (
    <Link
      href={href}
      aria-current={active ? "page" : undefined}
      className={cn(
        "flex items-center gap-2 rounded-control px-3 py-2 text-ink hover:bg-paper",
        active && "bg-paper font-medium",
      )}
    >
      <Icon className="size-4 text-teal-strong" aria-hidden="true" />
      {children}
    </Link>
  );
}

const NEXT: Record<ThemeChoice, ThemeChoice> = { system: "light", light: "dark", dark: "system" };
const ICON = { system: Monitor, light: Sun, dark: Moon } as const;

function ThemeToggle() {
  const [choice, setChoice] = useState<ThemeChoice>(themeChoice);
  const Icon = ICON[choice];
  return (
    <button
      type="button"
      onClick={() => {
        const next = NEXT[choice];
        setThemeChoice(next);
        setChoice(next);
      }}
      className="flex items-center gap-2 rounded-control px-3 py-2 text-muted hover:bg-paper hover:text-ink md:w-full"
    >
      <Icon className="size-4" aria-hidden="true" />
      {t.nav.theme[choice]}
    </button>
  );
}

function AboutLink() {
  const [active] = useRoute("/about");
  return (
    <Link
      href="/about"
      aria-current={active ? "page" : undefined}
      className={cn(
        "flex items-center gap-2 rounded-control px-3 py-2 text-muted hover:bg-paper hover:text-ink md:w-full",
        active && "bg-paper font-medium text-ink",
      )}
    >
      <Info className="size-4" aria-hidden="true" />
      {t.nav.about}
    </Link>
  );
}

/** Opens Ask Grace on any screen, also with Ctrl or Cmd and K. */
function AskButton() {
  const { open, setOpen } = useAskDrawer();
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() === "k" && (event.ctrlKey || event.metaKey) && !event.shiftKey) {
        event.preventDefault();
        setOpen(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [setOpen]);
  return (
    <button
      type="button"
      id={ASK_BUTTON}
      aria-expanded={open}
      aria-keyshortcuts="Control+K Meta+K"
      onClick={() => setOpen(!open)}
      className="flex items-center gap-2 rounded-control border border-line px-3 py-2 font-medium text-ink hover:bg-paper md:mx-2 md:mb-2"
    >
      <MessageCircle className="size-4 text-teal-strong" aria-hidden="true" />
      {t.nav.ask}
    </button>
  );
}

export function AppShell({ children }: { children: ReactNode }) {
  return (
    // A sidebar on wide windows; a top bar on narrow ones, including the
    // smallest window at 200% zoom (WCAG 1.4.10).
    <div className="flex min-h-screen flex-col md:flex-row">
      {/* A button, not a "#main" link: the URL hash holds the route. */}
      <button
        type="button"
        onClick={() => document.getElementById("main")?.focus()}
        className="sr-only focus:not-sr-only focus:absolute focus:left-2 focus:top-2 focus:z-10 focus:rounded-control focus:bg-surface focus:px-3 focus:py-2"
      >
        {t.skipToContent}
      </button>
      <aside
        className="flex shrink-0 flex-wrap items-center gap-x-2 border-b border-line bg-surface px-2 md:w-56 md:flex-col md:flex-nowrap md:items-stretch md:border-r md:border-b-0 md:px-0"
        aria-label={t.nav.label}
      >
        <div className="flex items-center gap-2 px-2 py-3 md:px-4 md:py-4">
          <GraceGlyph size={28} />
          <span className="font-display text-lg font-semibold">{t.appName}</span>
        </div>
        <AskButton />
        <nav aria-label={t.nav.main} className="md:px-2">
          <ul className="flex flex-wrap gap-1 md:block md:space-y-1">
            <li>
              <NavLink href="/home" icon={House}>
                {t.nav.home}
              </NavLink>
            </li>
            <li>
              <NavLink href="/projects" also="/handoffs" icon={FolderOpen}>
                {t.nav.projects}
              </NavLink>
            </li>
            <li>
              <NavLink href="/problems" icon={ClipboardList}>
                {t.nav.problems}
              </NavLink>
            </li>
            <li>
              <NavLink href="/sessions" icon={List}>
                {t.nav.sessions}
              </NavLink>
            </li>
            <li>
              <NavLink href="/suggest" also="/scoreboard" icon={Sparkles}>
                {t.nav.suggest}
              </NavLink>
            </li>
            <li>
              <NavLink href="/connections" icon={Settings}>
                {t.nav.connections}
              </NavLink>
            </li>
          </ul>
        </nav>
        <div className="ml-auto md:mt-auto md:ml-0 md:p-2">
          <TrayNote />
          <div className="flex flex-wrap md:block">
            <ThemeToggle />
            <AboutLink />
          </div>
        </div>
      </aside>
      <main id="main" tabIndex={-1} className="min-w-0 flex-1 outline-none">
        {children}
      </main>
      <AskDrawer />
    </div>
  );
}
