import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { outside } from "../../lib/outside.ts";
import { App } from "./App.tsx";
import "./popup.css";

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App outside={outside} />
    </StrictMode>,
  );
}
