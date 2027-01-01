// The made-up pages' chat box. Like the real ones, Enter and the button send.
window.sent = [];
const box = document.querySelector("[data-box]");
const send = () => {
  window.sent.push(box.textContent);
  box.textContent = "";
};
box.addEventListener("keydown", (event) => {
  if (event.key === "Enter" && !event.shiftKey) {
    event.preventDefault();
    send();
  }
});
document.querySelector("[data-send]").addEventListener("click", send);

// Like the real editors, it undoes edits made within a second of each other
// as one.
const earlier = [];
let now = box.innerHTML;
let edited = Number.NEGATIVE_INFINITY;
box.addEventListener("input", () => {
  if (performance.now() - edited >= 1000) earlier.push(now);
  now = box.innerHTML;
  edited = performance.now();
});
box.addEventListener("keydown", (event) => {
  if (event.key !== "z" || !(event.ctrlKey || event.metaKey)) return;
  event.preventDefault();
  now = earlier.pop() ?? now;
  box.innerHTML = now;
  edited = Number.NEGATIVE_INFINITY;
});
