# The store's rules, and how the extension does

Read on **2027-01-01** on Google's own pages. "Page date" is the "Last updated" date each page shows. Addresses start with `https://developer.chrome.com/docs/` unless a full one is given. Rules can change, so look again shortly before you submit.

**Fits** means checked in the code or by a test. **Open** means something is still missing.

## What it may ask for and do

| Rule | Page (page date) | The extension |
| --- | --- | --- |
| One narrow purpose that's easy to understand | `webstore/program-policies/quality-guidelines` (2024-07-10) | **Fits, by our wording.** Add my project info and Save this chat are both "carry project info between a web chat and Grace". A reviewer could see two purposes. |
| Ask for the narrowest permissions, and nothing for later | `webstore/program-policies/permissions` (2022-11-01) | **Fixed.** It used to ask for three whole sites. Now it gets only the open tab, after a click on its icon (`activeTab`), and Grace's address on this computer. Tests check both. |
| If two permissions would do, take the one that reaches the least data | `webstore/program-policies/user-data-faq` (2016-04-23) | **Fixed**, the same way. |
| No code from outside the package; what it does must be clear from the code | `webstore/program-policies/mv3-requirements` (2024-04-03) | **Fits.** The store script looks for outside code in the zip, and the extension's own policy blocks it. |
| Code may be minified, but not obfuscated | `webstore/review-process` (2021-12-10) | **Fits.** It's only minified. The readable code is public. |
| Nothing broken, and no features that don't work | `webstore/program-policies/minimum-functionality` (2022-11-01) | **Open.** It needs a Grace that can pair, and no public one can. |
| Don't send messages for someone without asking | `webstore/program-policies/policies` (2025-05-22) | **Fits.** It never sends. Tests check this on made-up pages. |
| Don't get around an AI's safety limits | `https://developer.chrome.com/blog/cws-policy-updates-2026` (2026-07-01, enforced from 2026-08-01) | **Fits.** It only puts in text that the person can see and edit. |

## Personal data

| Rule | Page (page date) | The extension |
| --- | --- | --- |
| Say what data is handled, even when it stays on the computer | `webstore/program-policies/user-data-faq`, question 3 (2016-04-23) | **Fits.** See `privacy.md` and the data table in `listing.md`. |
| Say it in the extension itself, before anything is collected, and get a clear yes | the same page, question 10 | **Fixed.** The pairing screen now says it, and the button is "Agree and pair". |
| Link a privacy policy in the form's own field | `webstore/troubleshooting`, "Purple Lithium" (2026-12-12) | **Open.** It's written. It needs a contact and a public address. |
| The form, the policy and the code must agree | `webstore/troubleshooting`, "Purple Argon" (2026-12-12) | **Fits**, if you tick the boxes as in `listing.md`. |
| Use data only for the one purpose; no selling, ads or lending; say so on a page of yours | `webstore/program-policies/limited-use` (2022-11-01) | **Fits.** The policy says so. |
| Send data safely | `webstore/program-policies/user-data-faq`, question 16 (2016-04-23) | **Fits.** Traffic to a program on the same computer doesn't need encryption. |

## Texts

| Rule | Page (page date) | The extension |
| --- | --- | --- |
| Name: at most 75 characters | `extensions/reference/manifest/name` (2013-05-12) | **Fits:** 32. |
| Short text: at most 132 characters, no formatting | `extensions/reference/manifest/description` (2013-05-12) | **Fits:** 113. |
| Name, short text, version and icons come from the zip | `webstore/prepare` (2026-12-18) | **Fits.** Changing them means uploading a higher version. |
| No long lists of sites or brands, and no keyword more than 5 times without need | `webstore/troubleshooting`, "Yellow Argon" (2026-12-12), and `webstore/program-policies/policies` (2025-05-22) | **Fits.** The three sites are named once, to say where it works. |
| Don't suggest another company made or supports it | `webstore/program-policies/impersonation-and-intellectual-property` (2022-11-01) | **Fits.** Their names aren't in the name, short text or pictures, and the long text says they don't endorse it. No logos. |

The pages I read give no limit for the long text.

## Pictures

All from `webstore/images` (2018-06-11).

| Rule | What we have |
| --- | --- |
| Icon: 128×128 PNG, with a 96×96 drawing and 16 clear pixels around it | **Fixed.** It used to fill nearly the whole square. A test checks it. |
| 1 to 5 screenshots, 1280×800 or 640×400, square corners, filled to the edge | Four at 1280×800. |
| Small tile, 440×280. Without one, the extension is shown after those that have one | One, without words. |
| Marquee, 1400×560. Optional | One, without words. |

## The account and the review

| Rule | Page (page date) |
| --- | --- |
| A one-time fee. The page names no amount, so "about $5" isn't confirmed | `webstore/register` (2026-11-02) |
| The account's email can't be changed later | `webstore/register` (2026-11-02) |
| 2-Step Verification must be on | `webstore/program-policies/policies` (2025-05-22) |
| A publisher name and a checked contact email. The listing shows both | `webstore/set-up-account` (2023-10-16) |
| The review usually takes days, and sometimes weeks. New developers and new extensions get a closer look | `webstore/review-process` (2021-12-10) |
| You can hold an approved extension back, for up to 30 days. Then it needs a new review | `webstore/publish` (2014-02-28) |
| Public, Unlisted and Private extensions all get the same review | `webstore/cws-dashboard-distribution` (2020-12-07) |
