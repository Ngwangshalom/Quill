import init, { run_program } from "./pkg/quill.js";

const ready = init();

self.onmessage = async (event) => {
  try {
    await ready;
  } catch (error) {
    self.postMessage({ failed: "Quill couldn't start in this browser." });
    return;
  }
  if (event.data === "ping") {
    self.postMessage({ ready: true });
    return;
  }
  try {
    self.postMessage({ report: run_program(event.data) });
  } catch (error) {
    self.postMessage({
      failed: "Quill stopped before it could run this program.",
    });
  }
};
