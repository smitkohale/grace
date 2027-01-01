# Putting Grace's extension in the Chrome Web Store

Nothing has been published, and no account was made. **Don't submit it yet:** the first point below would probably get it refused.

| File | What it's for |
| --- | --- |
| `listing.md` | Every text to paste in the store's forms |
| `privacy.md` | The privacy policy, for people to read |
| `rules.md` | The store's rules, with addresses and dates |
| `pictures/` | The pictures to upload |

## What could make the store refuse it

1. **A reviewer can't make it work.** The extension needs Grace on the same computer. No public release has the extension's side, and Grace has no screen yet that shows the pairing code. The store refuses features that don't work.
2. **It asks for three whole sites.** The store wants the permission that reaches the least. Chrome's `activeTab` gives access to one tab, only after a click on the extension. It might replace the three site permissions, and make the warning at install milder. It would be a new permission, so it isn't done or tried. Decide before you submit.
3. **The privacy policy isn't public, and has blanks.** Its address works once this folder is on `main`. It needs a contact and a date.
4. **A site may have changed its page.** The extension has never been tried on the real sites. If a button fails for the reviewer, that's a broken feature.
5. **Two buttons could look like two purposes.** The wording in `listing.md` ties them together. A reviewer decides.

## What isn't proven

- **The real ChatGPT, Claude and Gemini pages.** All tests use made-up pages. `extension/README.md` has the 15-minute try.
- **The fee.** The store's page names no amount. You'll see it before you pay.
- **Some labels in the store's forms.** The public pages don't list the data boxes or the categories word for word.
- **Deleting a saved chat later.** Grace has no button for it, and the policy says so. A button would be better for people, and easier to defend.

## Before you start

1. Release a public Grace that can show the pairing code and talk to the extension.
2. Try the extension on the three real sites with the steps in `extension/README.md`. Fix what fails.
3. Decide about `activeTab` (point 2 above).
4. Fill in every `[BLANK: …]` in `privacy.md` and `listing.md`. Use a contact address you're happy for everyone to see.
5. Put this folder on `main`. Open the policy's address in a private window, and check that it shows.
6. Look at `rules.md` again. If it's more than a month old, have the pages read again.

## Make the files to upload

7. In a terminal in the `grace` folder, run:

   ```bash
   pnpm install
   ```

   ```bash
   pnpm -C extension exec playwright install chromium
   ```

   ```bash
   pnpm -C extension for-store
   ```

   The second one gets the browser that draws the pictures, and is only needed once. The last one builds the zip, checks what's in it and draws the pictures again. The zip lands in `extension/.output/`, named `graceextension-`, the version, then `-chrome.zip`. On a Mac, press Cmd+Shift+. to see that folder.

8. Look at the pictures in `docs/store/pictures/`. They show the real extension on a made-up chat page.

## Make your account (only you can do this)

9. Choose the Google account. Its email can't be changed later for the store, so you may want one just for this.
10. Turn on 2-Step Verification for it.
11. Open the [developer dashboard](https://chrome.google.com/webstore/devconsole), read and accept the agreement, and pay the one-time fee.
12. On the **Account** page, fill in the publisher name and a contact email, and click the link the store emails you. Both are shown to everyone. If it asks whether you're a trader, that's a legal question about you, so answer it yourself.

## Upload and submit (only you can do this)

13. Choose **Add new item** and upload the zip.
14. **Store listing:** paste the texts from `listing.md` and add the pictures.
15. **Privacy:** paste the single purpose, the reason for each permission and the remote code answer. Tick the data boxes as in the table, and add the policy's address.
16. **Distribution:** choose who can find it. **Unlisted** is a calm start: only people with the link see it. The review is the same.
17. **Test instructions:** paste the steps for the reviewer.
18. Choose **Submit for Review**. Untick the box that publishes it by itself, so you can look once more after it's approved. Then you have 30 days to publish.

## Afterwards

- **If it's refused,** the email names a rule by a colour and a metal, such as "Yellow Magnesium". The [list](https://developer.chrome.com/docs/webstore/troubleshooting) says what each means.
- **For a new version,** raise `version` in `extension/package.json`, then repeat steps 7, 13 and 18. The store only takes a higher number.
