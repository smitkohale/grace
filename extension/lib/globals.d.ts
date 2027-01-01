import type { Page } from "./page.ts";

declare global {
  /** The open site's adapter. Only the extension's own scripts can see it. */
  var gracePage: Page;
}
