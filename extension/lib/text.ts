// The text of a message as a person sees it: Markdown-like, without buttons,
// labels for screen readers, or anything hidden.

const SKIP =
  'button, svg, style, script, noscript, template, [hidden], [aria-hidden="true"], .sr-only, .cdk-visually-hidden';
/** Blocks with an empty line around them. */
const APART = /^(P|H[1-6]|UL|OL|PRE|BLOCKQUOTE|TABLE|HR)$/;
/** Blocks that only start a new line. */
const LINE = /^(DIV|LI|TR|SECTION|ARTICLE|FIGURE|DETAILS|SUMMARY|DT|DD)$/;
const FENCE = "```";

export function textOf(root: Element, skip = "", preformatted = false): string {
  const skipped = skip ? `${SKIP}, ${skip}` : SKIP;
  let out = "";
  let breaks = 0; // lines to start before the next words
  let indent = "";
  let inItem = false;
  let atMarker = false; // right after a list item's "- "

  function write(words: string) {
    if (out && breaks) out = `${out.trimEnd()}${"\n".repeat(breaks)}${indent}`;
    breaks = 0;
    atMarker = false;
    out += words;
  }

  /** Starts at least this many lines before whatever comes next. */
  function gap(lines: number) {
    if (!atMarker) breaks = Math.max(breaks, inItem ? 1 : lines);
  }

  function words(node: Text) {
    const space = node.parentElement ? getComputedStyle(node.parentElement).whiteSpace : "";
    if (preformatted || (/^(pre|break)/.test(space) && node.data.trim())) return write(node.data);
    const text = node.data.replace(/\s+/g, " ");
    const clean = breaks > 0 || /(^|\s)$/.test(out) ? text.trimStart() : text;
    if (clean) write(clean);
  }

  function item(element: Element) {
    const list = element.parentElement;
    const marker = list?.tagName === "OL" ? `${[...list.children].indexOf(element) + 1}. ` : "- ";
    write(marker);
    const outside = { indent, inItem };
    indent += " ".repeat(marker.length);
    inItem = true;
    atMarker = true;
    element.childNodes.forEach(walk);
    atMarker = false;
    ({ indent, inItem } = outside);
  }

  function walk(node: Node) {
    if (node.nodeType === Node.TEXT_NODE) return words(node as Text);
    if (node.nodeType !== Node.ELEMENT_NODE) return;
    const element = node as Element;
    const tag = element.tagName.toUpperCase();
    if (element.matches(skipped) || getComputedStyle(element).display === "none") return;
    if (tag === "BR") {
      if (preformatted) write("\n");
      else breaks += 1;
      return;
    }
    // A formula, as it was written.
    const formula =
      element.getAttribute("data-math") ??
      (tag === "MATH" ? element.querySelector("annotation")?.textContent : null);
    if (formula) return write(`$${formula.trim()}$`);

    const size = APART.test(tag) ? 2 : LINE.test(tag) ? 1 : 0;
    if (size) gap(size);
    if (tag === "PRE") {
      const code = element.querySelector("code, .cm-content") ?? element;
      const lines = textOf(code, skip, true).replace(/\n$/, "");
      write([FENCE, lines, FENCE].join("\n"));
    } else if (tag === "TR") {
      const cells = [...element.children].map((cell) => textOf(cell, skip).replace(/\s+/g, " "));
      write(cells.join(" | "));
    } else if (tag === "LI") {
      item(element);
    } else {
      if (/^H[1-6]$/.test(tag)) write(`${"#".repeat(Number(tag[1]))} `);
      element.childNodes.forEach(walk);
    }
    if (size) gap(size);
  }

  root.childNodes.forEach(walk);
  return preformatted ? out : out.trim();
}
