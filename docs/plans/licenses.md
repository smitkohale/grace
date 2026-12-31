# Other people's licenses

*Approved by the maintainer on 2026-12-31, without the AppImage check. Built the same day.*

**Why:** Grace's installers carry other people's code and fonts. Most of their licenses ask for their text to come along, and until now none did.

## What gets built

1. `scripts/licenses.mjs` writes `ui/public/licenses.json`: the name, version, license and full text of everything that ships. It isn't committed, because it's made each time the app is built. It fails, and so does the build, when a part has no text for its license.
   - **Rust:** what `grace-app` and `grace-cli` use on Windows, both kinds of Mac, and Linux, from `cargo metadata`. This counts a few optional parts nobody turned on, which does no harm.
   - **The window:** the UI's production npm packages, and Tailwind, whose base styles are in the page.
   - **Fonts:** Inter, Space Grotesk and JetBrains Mono.
   - **Hidden inside the programs:** Rust's standard library, SQLite, and Microsoft's WebView2 loader.
2. `assets/licenses/` keeps the texts their authors left out of the package, each with its source.
3. An "About Grace" page, linked at the bottom of the sidebar, shows her version and every text. MPL-2.0 parts say where their source is.
4. CI runs the script and its tests on every change.

## Approaches

- **Our own script** (chosen): covers Rust, npm and fonts alike, and adds no dependency.
- **`cargo-about`:** covers only Rust, and everyone who builds Grace would have to install it.
- **Committing the file:** it could be read on GitHub, but each dependency update would need another step, and Rust's own notices change every six weeks.

## Not included

- The AppImage also carries Linux's web engine and other system libraries, many under the LGPL. Checked on 2027-01-01: most notices come along, the full texts don't, and some parts are GPL. The maintainer chose to stop making the AppImage (`docs/STATUS.md`).
- The versions already public stay as they are. People get this with the next release.
