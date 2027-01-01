# M6: the screens

Started 2027-01-01. The maintainer asked for all sessions to be put to work, which replaces R2's wait for this part. It builds what `m6-packs-proxy.md` lists under "For the screens".

## Steps

- [x] 1. About you (Connections), and the text for a web chat (a page of its own, linked from the project and Home)
- [x] 2. Ollama through Grace, with the question about each cloud model (Connections)
- [x] 3. Browser extension: pair and unpair (Connections)
- [x] 4. A chat with Ollama: what its requests lost, and Delete
- [ ] 5. Notifications open the right page
- [ ] 6. End to end, contrast, 320 px, screenshots, a review of the whole

## Where things are

- `ui/src/lib/outside.ts`: these screens' part of the API
- `ui/src/routes/PackPage.tsx`, and in `ui/src/components/`: `PackLink`, `AboutYou`, `OllamaProxy`, `BrowserPairing`, `KeptChat`
- All words are in one block, `outside`, in `en.ts`
