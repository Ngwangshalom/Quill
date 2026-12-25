const vscode = require("vscode");
const { spawn } = require("child_process");

// Each kind of Quill word has its own color. Dark colors sit on a dark editor.
// Light colors sit on paper. Change PALETTE_MARK when these colors change,
// or an editor that already saved the old set will keep it.
//
// A word gets a color only once the language has it.
const DARK = {
  say: "#F0A35E",
  when: "#7EAEF5",
  truth: "#5ECA8C",
  bind: "#C9A6F2",
  check: "#F0A0B4",
  logic: "#5EC4C0",
  loop: "#C6D86A",
  list: "#D4896A",
  record: "#A8C5A0",
  of: "#E8C547",
  at: "#B07CFF",
  ask: "#6EC1D6",
  text: "#949CF5",
  fn: "#E8A0D4",
  maybe: "#F0B090",
  failure: "#E08A8A",
  contract: "#C8A06A",
  rule: "#6AA8C8",
  money: "#8FD3B5",
  chance: "#E6A07A",
  clock: "#8DBF6A",
  module: "#A8C0D8",
  permit: "#C47848",
  askModel: "#E57BE0",
  number: "#E7C98A",
  string: "#F3E6D0",
  name: "#F7F1E8",
  comment: "#9A9186",
  operator: "#B7A898",
  escape: "#FFBE7A",
};

const LIGHT = {
  say: "#C45C12",
  when: "#1D408A",
  truth: "#157A42",
  bind: "#6E4A96",
  check: "#9A3D6A",
  logic: "#0F6E68",
  loop: "#5A6A14",
  list: "#8C4E32",
  record: "#3E5C32",
  of: "#8A5A00",
  at: "#5C2E9A",
  ask: "#15556A",
  text: "#3A44A0",
  fn: "#8A3D78",
  maybe: "#A85A38",
  failure: "#A33B3B",
  contract: "#7A5A20",
  rule: "#1A5270",
  money: "#2E7A5C",
  chance: "#9A4E28",
  clock: "#3E6A1E",
  module: "#3D5270",
  permit: "#8C4E20",
  askModel: "#8E2C8A",
  number: "#9A4A12",
  string: "#6B3A22",
  name: "#1C1916",
  comment: "#8A8175",
  operator: "#5C4632",
  escape: "#C45C12",
};

const PALETTE_MARK = { dark: "#8DBF6A", light: "#3E6A1E" };

const SCOPE = {
  say: "keyword.other.say.quill",
  when: "keyword.control.conditional.quill",
  truth: "constant.language.quill",
  bind: "keyword.other.bind.quill",
  check: "keyword.other.check.quill, keyword.control.example.quill",
  logic: "keyword.operator.logical.quill",
  loop: "keyword.control.loop.quill",
  list: "keyword.other.list.quill",
  record: "keyword.other.record.quill",
  of: "keyword.other.of.quill",
  at: "keyword.other.at.quill",
  ask: "keyword.other.ask.quill",
  text: "keyword.other.text.quill",
  fn: "keyword.other.function.quill",
  maybe: "keyword.other.maybe.quill",
  failure: "keyword.other.failure.quill",
  contract: "keyword.other.contract.quill, variable.language.result.quill",
  rule: "keyword.other.rule.quill",
  money: "keyword.other.money.quill",
  chance: "keyword.other.chance.quill",
  clock: "keyword.other.clock.quill",
  module: "keyword.other.module.quill",
  permit: "keyword.other.permit.quill",
  askModel: "keyword.other.ask-model.quill",
  number: "constant.numeric.quill",
  string:
    "string.quoted.double.quill, string.quoted.triple.quill, punctuation.definition.string.begin.quill, punctuation.definition.string.end.quill",
  name: "variable.other.quill",
  comment: "comment.line.double-dash.quill",
  operator:
    "keyword.operator.quill, meta.interpolation.quill, punctuation.definition.interpolation.begin.quill, punctuation.definition.interpolation.end.quill",
  escape: "constant.character.escape.quill",
};

function isLight(kind) {
  return kind === vscode.ColorThemeKind.Light || kind === vscode.ColorThemeKind.HighContrastLight;
}

function quillRules(palette) {
  return Object.keys(SCOPE).map((name) => ({
    scope: SCOPE[name],
    settings: { foreground: palette[name] },
  }));
}

/** Keep every other language's colors. Replace only rules that belong to Quill. */
async function applyColors(kind) {
  const palette = isLight(kind) ? LIGHT : DARK;
  const marker = isLight(kind) ? PALETTE_MARK.light : PALETTE_MARK.dark;
  const config = vscode.workspace.getConfiguration();
  const current = config.get("editor.tokenColorCustomizations") || {};
  const rules = Array.isArray(current.textMateRules) ? current.textMateRules : [];
  const already = rules.some(
    (rule) => rule.scope === "meta.quill.palette" && rule.settings && rule.settings.foreground === marker,
  );
  if (already) return;
  const kept = rules.filter((rule) => !String(rule.scope || "").includes("quill"));
  const next = kept.concat(quillRules(palette), [
    { scope: "meta.quill.palette", settings: { foreground: marker } },
  ]);
  try {
    await config.update(
      "editor.tokenColorCustomizations",
      { ...current, textMateRules: next },
      vscode.ConfigurationTarget.Global,
    );
  } catch (_err) {
    // The editor refused the write. Quill still colors by scope, using the theme.
  }
}

function frame(message) {
  const body = JSON.stringify(message);
  return `Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`;
}

function startChecker(context) {
  const quill = process.env.QUILL_PATH || "quill";
  let child;
  try {
    child = spawn(quill, ["lsp"], { stdio: ["pipe", "pipe", "ignore"] });
  } catch (_err) {
    return;
  }
  child.stdin.on("error", () => {});

  const problems = vscode.languages.createDiagnosticCollection("quill");
  context.subscriptions.push(problems);
  let buffer = Buffer.alloc(0);
  let nextId = 1;
  const open = new Map();
  // Requests that wait for an answer, by id. Each gets the result, or null when there is none.
  const waiting = new Map();
  // What the editor can ask Quill for, once Quill says it can answer.
  let providers = [];

  function answer(id, result) {
    const done = waiting.get(id);
    if (!done) return;
    waiting.delete(id);
    done(result);
  }

  function request(method, params, done) {
    const id = nextId++;
    waiting.set(id, done);
    send({ jsonrpc: "2.0", id, method, params });
    return id;
  }

  // Without the quill program nothing is tidied, and saving still works.
  function stopped() {
    providers.forEach((provider) => provider.dispose());
    providers = [];
    [...waiting.keys()].forEach((id) => answer(id, null));
  }
  child.on("error", stopped);
  child.on("exit", stopped);

  /** Ask Quill about a document. Null when there is no answer, or when the text has changed. */
  function ask(method, document, more, token) {
    if (token.isCancellationRequested) return Promise.resolve(null);
    const version = document.version;
    if (!open.has(document.uri.toString())) watch(document);
    return new Promise((resolve) => {
      let timer;
      let cancelled;
      const id = request(
        method,
        { textDocument: { uri: document.uri.toString() }, ...more },
        (result) => {
          clearTimeout(timer);
          if (cancelled) cancelled.dispose();
          // An answer for an older text would point at the wrong place, or undo what
          // was typed since.
          resolve(document.version === version ? result : null);
        },
      );
      timer = setTimeout(() => answer(id, null), 5000);
      cancelled = token.onCancellationRequested(() => answer(id, null));
    });
  }

  function rangeOf(range) {
    return new vscode.Range(
      range.start.line,
      range.start.character,
      range.end.line,
      range.end.character,
    );
  }

  /** The standard layout. Used on save and by Format Document. */
  async function tidy(document, _options, token) {
    const options = { tabSize: 2, insertSpaces: true };
    const edits = await ask("textDocument/formatting", document, { options }, token);
    if (!Array.isArray(edits)) return [];
    return edits.map((edit) => new vscode.TextEdit(rangeOf(edit.range), edit.newText));
  }

  /** What the name under the pointer is. */
  async function hover(document, position, token) {
    const { line, character } = position;
    const more = { position: { line, character } };
    const found = await ask("textDocument/hover", document, more, token);
    if (!found) return null;
    return new vscode.Hover(new vscode.MarkdownString(found.contents.value), rangeOf(found.range));
  }

  /** Where the name under the cursor was made. */
  async function definition(document, position, token) {
    const { line, character } = position;
    const more = { position: { line, character } };
    const place = await ask("textDocument/definition", document, more, token);
    return place ? new vscode.Location(vscode.Uri.parse(place.uri), rangeOf(place.range)) : null;
  }

  function send(message) {
    if (!child.stdin.writable) return;
    child.stdin.write(frame(message));
  }

  function sendDocument(uri, text) {
    send({
      jsonrpc: "2.0",
      method: "textDocument/didChange",
      params: {
        textDocument: { uri },
        contentChanges: [{ text }],
      },
    });
  }

  child.stdout.on("data", (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    while (true) {
      const headerEnd = buffer.indexOf("\r\n\r\n");
      if (headerEnd < 0) return;
      const header = buffer.slice(0, headerEnd).toString("utf8");
      const match = header.match(/Content-Length:\s*(\d+)/i);
      if (!match) {
        buffer = buffer.slice(headerEnd + 4);
        continue;
      }
      const length = Number(match[1]);
      const start = headerEnd + 4;
      if (buffer.length < start + length) return;
      const body = buffer.slice(start, start + length).toString("utf8");
      buffer = buffer.slice(start + length);
      let message;
      try {
        message = JSON.parse(body);
      } catch (_err) {
        continue;
      }
      if (message.method === "textDocument/publishDiagnostics" && message.params) {
        const uri = vscode.Uri.parse(message.params.uri);
        const diagnostics = (message.params.diagnostics || []).map(
          (item) =>
            new vscode.Diagnostic(
              new vscode.Range(
                item.range.start.line,
                item.range.start.character,
                item.range.end.line,
                item.range.end.character,
              ),
              item.message,
              vscode.DiagnosticSeverity.Error,
            ),
        );
        diagnostics.forEach((item) => {
          item.source = "quill";
        });
        problems.set(uri, diagnostics);
      } else if (message.id !== undefined && !message.method) {
        answer(message.id, message.error ? null : message.result);
      }
    }
  });

  request("initialize", { processId: process.pid, capabilities: {}, rootUri: null }, (result) => {
    // An older quill can't do all of this, so the editor is offered only what it can.
    const can = (result && result.capabilities) || {};
    const languages = vscode.languages;
    if (can.documentFormattingProvider) {
      const provider = { provideDocumentFormattingEdits: tidy };
      providers.push(languages.registerDocumentFormattingEditProvider("quill", provider));
    }
    if (can.hoverProvider) {
      providers.push(languages.registerHoverProvider("quill", { provideHover: hover }));
    }
    if (can.definitionProvider) {
      const provider = { provideDefinition: definition };
      providers.push(languages.registerDefinitionProvider("quill", provider));
    }
  });
  send({ jsonrpc: "2.0", method: "initialized", params: {} });

  function watch(document) {
    if (document.languageId !== "quill") return;
    const uri = document.uri.toString();
    if (!open.has(uri)) {
      open.set(uri, true);
      send({
        jsonrpc: "2.0",
        method: "textDocument/didOpen",
        params: {
          textDocument: { uri, languageId: "quill", version: document.version, text: document.getText() },
        },
      });
      return;
    }
    sendDocument(uri, document.getText());
  }

  vscode.workspace.textDocuments.forEach(watch);
  context.subscriptions.push(vscode.workspace.onDidOpenTextDocument(watch));
  context.subscriptions.push(
    vscode.workspace.onDidChangeTextDocument((event) => watch(event.document)),
  );
  context.subscriptions.push(
    vscode.workspace.onDidCloseTextDocument((document) => {
      const uri = document.uri.toString();
      open.delete(uri);
      problems.delete(document.uri);
      send({
        jsonrpc: "2.0",
        method: "textDocument/didClose",
        params: { textDocument: { uri } },
      });
    }),
  );
  context.subscriptions.push({
    dispose() {
      stopped();
      send({ jsonrpc: "2.0", method: "exit" });
      child.kill();
    },
  });
}

function activate(context) {
  applyColors(vscode.window.activeColorTheme.kind);
  context.subscriptions.push(
    vscode.window.onDidChangeActiveColorTheme((theme) => applyColors(theme.kind)),
  );
  // The checker runs the quill program, so a folder in Restricted Mode gets colors
  // and the feather now, and the rest once the folder is trusted.
  if (vscode.workspace.isTrusted) {
    startChecker(context);
  } else {
    context.subscriptions.push(vscode.workspace.onDidGrantWorkspaceTrust(() => startChecker(context)));
  }
}

function deactivate() {}

module.exports = { activate, deactivate };
