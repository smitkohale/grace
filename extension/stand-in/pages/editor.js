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
