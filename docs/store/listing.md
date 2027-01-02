# What to type in the store's forms

Copy each quoted text as it is. Every sentence was checked against the code on 2027-01-02. If the extension changes, these texts have to change with it.

## Name and short text

These two come from the extension itself, and the form doesn't let you edit them.

> Grace: project info for your AI chats

> Puts your project info in an AI's chat box, and saves a chat to the Grace app on your computer when you ask.

## Long text

> Starting a new AI chat often means explaining your project again. Grace keeps your project info on your computer, and this extension puts it in the chat box for you.
>
> You need the free Grace app on the same computer. The extension does nothing without it.
>
> ADD MY PROJECT INFO
> Pick a project and press one button. Its rules, decisions and where you left off go in the chat box, as much as fits. So does the short profile you wrote in Grace, if you did. You can look at the text first. The extension never sends it: you read it, then send it yourself.
>
> SAVE THIS CHAT
> Press the button to save the open conversation to the Grace app, under the project you picked. It saves the messages the page has loaded. Changed your mind? Undo is right there.
>
> YOUR PRIVACY
> • It can reach a page only after you click its icon there, and reads a conversation only when you press Save this chat.
> • What it reads goes to the Grace app on your computer, and nowhere else.
> • There's no account, no ads and no tracking.
> • Before you pair it, it tells you what it reads and asks you to agree.
>
> WHERE IT WORKS
> On the websites of ChatGPT, Claude and Gemini. Their makers didn't make this extension and don't endorse or support it. If one of them changes its page, a button can stop working there until an update. When the extension notices, it tells you so.
>
> Grace is open source: https://github.com/smitkohale/grace

## Other fields on the listing tab

- **Category:** the closest one to productivity. The pages I read don't list the names, so pick from the form.
- **Language:** English.
- **Store icon:** it's in the zip. If the form asks for it, use `extension/public/icon/128.png`.
- **Screenshots:** `pictures/1-insert.png`, `2-look.png`, `3-save.png` and `4-pair.png`, in that order.
- **Small promo tile:** `pictures/tile-440x280.png`.
- **Marquee:** `pictures/marquee-1400x560.png`. It's optional.
- **Official URL:** leave it empty. It needs a website you've proved is yours.
- **Homepage URL:** `https://github.com/smitkohale/grace`
- **Support URL:** `https://github.com/smitkohale/grace/issues/new?template=problem.yml`
- **Mature content:** no.

## Single purpose

> Grace carries project info between a web AI chat and the Grace app on the user's own computer. It puts a project's info in the chat box, and saves the open chat to that app. Both happen only when the user presses a button.

## Why each permission is needed

### `activeTab`

> Lets the extension work in the open tab, only after the user clicks the extension's icon there. It uses this to put the project's info in the page's chat box, and to read the open chat when the user presses Save this chat. It works on three chat sites. On any other site it does nothing to the page.

### `scripting`

> When the user presses Add my project info or Save this chat, the extension runs its own packaged script in the open tab. The script puts the text in the chat box, or reads the chat's messages. Nothing runs in a page before a button is pressed, and no code comes from outside the package.

### `storage`

> Keeps two things in the browser: the key that pairs the extension with the Grace app, and the last project the user picked. Unpairing removes both.

### `http://127.0.0.1:24723/*`

> This address is the user's own computer, where the Grace app listens. The extension gets the projects and their info from it, and sends it the chats the user saves. It's the only address the extension connects to.

## Remote code

Answer **No**.

> All code is in the package. It loads no scripts from elsewhere and doesn't turn text into code. From the Grace app it gets only data, such as project names and the text to insert.

## Data use

The store counts data that never leaves the computer too, so "we collect nothing" would be wrong here. The exact words of the boxes weren't on the pages I read, so match them by meaning.

| Kind of data | Tick? | Why |
| --- | --- | --- |
| Website content | **Yes** | Save this chat reads the messages, title and address of the open chat. |
| Personal communications | **Yes** | A saved chat is a conversation. An AI chat may not be what the store means, but ticking it is the safe choice. |
| Authentication information | **Yes** | It handles Grace's own pairing code and key, and sends them to the Grace app. It never touches a website's password or login. This one is a judgement: the safe choice is to declare it. |
| Personally identifiable information | No | It asks for none. The project info can include the short profile the person wrote in Grace, and the extension only passes it to the chat box. |
| Health, financial and payment information | No | It asks for none. |
| Location | No | It never asks for it. |
| Web history | No | It keeps no list of visited pages. Only a saved chat's own address is kept, as part of that chat. |
| User activity | No | It records no clicks, typing or movement. |

A chat can contain anything the person wrote in it. The privacy policy says so.

Then tick the statements that the data isn't sold, isn't used for anything but the single purpose, and isn't used for lending or credit. All three are true of the code.

**Privacy policy URL:** `https://github.com/smitkohale/grace/blob/main/docs/store/privacy.md`. It works once this folder is on `main`.

## Instructions for the reviewer

Paste this in the **Test instructions** tab. Fill in the blanks first: until a public Grace can do steps 1 and 2, don't submit.

> The extension works with the free Grace app on the same computer. No account or password is needed for Grace.
>
> 1. Install Grace from [BLANK: address of the release] and open it.
> 2. In Grace, open Settings and choose Pair a browser. It shows a six-digit code that lasts five minutes.
> 3. Open one of the three chat sites and start a chat. You may need your own account there.
> 4. Click the extension's icon, type the code and press Agree and pair.
> 5. Pick a project and press Add my project info. The text appears in the chat box and isn't sent. [BLANK: how to get a project in Grace on a fresh computer]
> 6. In a chat with at least one question and one answer, press Save this chat. Then press Undo to take it back.
