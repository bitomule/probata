// implements: clients
// Starts `probata lsp` for .probata and .feature files. All language features live in the server.
const fs = require("fs");
const path = require("path");
const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

function binary() {
  const configured = vscode.workspace.getConfiguration("probata").get("path");
  if (configured) return configured;
  for (const folder of vscode.workspace.workspaceFolders ?? []) {
    const built = path.join(folder.uri.fsPath, ".bazel-links", "bazel-bin", "probata");
    if (fs.existsSync(built)) return built;
  }
  // Where install.sh puts it; an editor opened from the Dock may not see the shell's PATH.
  const installed = path.join(require("os").homedir(), ".local", "bin", "probata");
  if (fs.existsSync(installed)) return installed;
  return "probata";
}

function activate(context) {
  const command = binary();
  client = new LanguageClient(
    "probata",
    "Probata",
    { run: { command, args: ["lsp"] }, debug: { command, args: ["lsp"] } },
    {
      documentSelector: [{ scheme: "file", language: "probata" }, { scheme: "file", pattern: "**/*.feature" }],
      initializationOptions: { roots: vscode.workspace.getConfiguration("probata").get("roots") ?? [] },
      synchronize: { fileEvents: vscode.workspace.createFileSystemWatcher("**/*.{probata,feature,toml,md}") },
    },
  );
  client.start().catch((e) =>
    vscode.window.showErrorMessage(`Probata: cannot start \`${command} lsp\`: ${e.message}. Build it with \`bazelisk build //:probata\` or set probata.path.`),
  );
  context.subscriptions.push({ dispose: () => client && client.stop() });
}

function deactivate() {
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
