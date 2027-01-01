import { defineUnlistedScript } from "wxt/utils/define-unlisted-script";
import { adapterFor } from "../lib/page.ts";
import { chatgpt } from "../lib/sites/chatgpt.ts";

// The popup puts this into the open tab when a button is pressed (lib/outside.ts).
export default defineUnlistedScript(() => {
  globalThis.gracePage = adapterFor(chatgpt);
});
