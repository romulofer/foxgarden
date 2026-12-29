<div align="center">

# 🦊 FoxGarden

[![Buy Me A Coffee](https://img.shields.io/badge/Buy%20Me%20A%20Coffee-legendaryredfox-FFDD00?logo=buymeacoffee&logoColor=black)](https://buymeacoffee.com/legendaryredfox)


**A lightning-fast, native IDE for any language, written entirely in Rust.**
**Uma IDE nativa e ultrarrápida para qualquer linguagem, escrita inteiramente em Rust.**

[![License: MIT](https://img.shields.io/badge/License-MIT-informational.svg)](LICENSE)
![Rust](https://img.shields.io/badge/Rust-2024-orange.svg?logo=rust)
![Platforms](https://img.shields.io/badge/platforms-Linux%20%C2%B7%20macOS%20%C2%B7%20Windows-success.svg)
![Languages](https://img.shields.io/badge/UI-English%20%C2%B7%20Portugu%C3%AAs-blueviolet.svg)

![FoxGarden editor](docs/screenshots/editor.png)

**[English](#-english) · [Português](#-português)**

</div>

---

## 🇬🇧 English

### What is it?

FoxGarden is a native desktop IDE that holds itself to
[Zed](https://zed.dev)'s bar for **startup time, input latency, and idle
resource use** — no Electron, no JVM to boot the editor itself. Its core knows
no language: each one is an extension. Java and Kotlin with Spring Boot go
deepest (Maven/Gradle awareness, a debugger, static analysis); Python,
JavaScript / TypeScript, HTML / CSS, Svelte and Lua come with highlighting and
real language servers, and more can be added from disk. 🚀

> 💡 The editor is pure Rust ([`egui`](https://github.com/emilk/egui) +
> [`tree-sitter`](https://tree-sitter.github.io) + [`ropey`](https://github.com/cessen/ropey)).
> Language intelligence comes from real tools it drives out-of-process
> (jdt.ls, kotlin-language-server, Jedi, `typescript-language-server`,
> `lua-language-server`, Maven/Gradle, DAP, Checkstyle/PMD/SpotBugs).

### ✨ Highlights

| | |
|---|---|
| 🧠 **Language intelligence** | Diagnostics, hover, go-to-definition, find-references, rename, **quick-fix (Alt+Enter)**, which also adds a missing Lombok or Spring Boot starter to `pom.xml`/`build.gradle`, and peek — via jdt.ls & kotlin-language-server, plus Jedi (Python), `typescript-language-server` / TypeScript 7's native `tsc` (JS/TS) and the VS Code HTML, CSS and JSON servers |
| ▶ **Run markers** | A ▶ beside a `main` runs it, with the arguments and variables of its run configuration if it has one (Run > Configuration chooses the one `Ctrl+F5` and `F5` take; a configuration may also run some or all of the tests, with variables and, on the JVM, VM arguments of their own, or a task of the build tool, such as `clean verify`, `bootRun` or `run build`, with a summary of the tests it ran, integration tests too, for Maven and Gradle); beside a test class or a single `@Test` method it runs just that, through Maven or Gradle. A Python file with a main guard runs with the project's virtual environment, and a pytest test or test class runs through it, ending with a pass/fail summary. A JavaScript or TypeScript file with a `require.main === module` or `import.meta.main` guard runs with `node` (`bun` in a Bun project), a Jest, Vitest, Bun or `node:test` test or group runs on its own from its ▶ and ends with a pass/fail summary, each `package.json` script is a palette task run through npm, pnpm, Yarn or Bun, and Run Project (`Ctrl+F5`) runs its `dev`, `start` or `serve` script, or that of the only workspace member with one. A web address in the output, such as a dev server's, opens in the browser with a click. A Java or Kotlin file with a `main` in a folder without Maven or Gradle is compiled by itself, with `javac` or `kotlinc`, and run or debugged. A Python, JavaScript, TypeScript or Lua file needs neither a guard nor a project file: Run ▸ Run File, also in its tab's menu, runs it as it is, and in a folder with no build tool `Ctrl+F5` runs the one on screen. `Ctrl+Shift+F5` starts the last run or test again, and a button above the log reruns only the tests that failed (Maven, Gradle, pytest, Jest, Vitest, Playwright, Bun, `node:test` and busted) |
| 📦 **Build-tool aware** | Maven & Gradle classpath resolution and project Java-version detection; build / run / test from the Run menu |
| 🐞 **Debugger** | Right-click a Java or Kotlin ▶ to debug that `main`, test class or single test; breakpoints, kept between sessions (right-click one to pause only when a condition holds or on its nth hit, or to print a message instead of pausing), a pause where an exception is thrown (Run > Pause on Exceptions: uncaught ones, caught ones too, or only those of the classes you name), call stack (a click on a frame shows its variables, library source included), variables you can expand, a variable's value when you hover it in the editor (Java's `static` fields included), expressions, completed as you type them, evaluated on the spot or watched at every pause, and stepping over the Debug Adapter Protocol (`F5`, `F9`, `F10`, `F11`, as in VS Code), with the program's output in the Build tab. In Kotlin, breakpoints take a hit count but no condition or message, and expressions are variables and their properties. Python files and pytest tests are debugged the same way, with `debugpy` from the project's environment, and so are JavaScript and TypeScript on Node.js (a file, a test, a `package.json` script), with `vscode-js-debug`, installed the first time. In both, the programs that the debugged one starts pause too |
| 🌱 **Spring-aware** | Endpoint map, `application.properties`/`.yml` autocomplete, completion of Spring and Lombok annotations with auto-import; a map of the project's beans, which one goes where, as a list and a graph (Tools > Component Map) |
| 🔀 **Git built in** | Diff gutter, inline blame, stage / commit / push, per-hunk staging |
| 🔎 **Static analysis** | Checkstyle, PMD & SpotBugs — installed and uninstalled from inside the app |
| ✂️ **Split-pane editing** | Two editor panes side by side over one project, each with its own tabs |
| 🧩 **Extension-based** | Java, Kotlin, Spring, Maven & Gradle; Kotlin Multiplatform; Python; JavaScript / TypeScript / HTML / CSS; Svelte; and Lua with LÖVE are each an extension behind a small API — the editor core is language-agnostic |
| 🎯 **Kotlin Multiplatform** | Source-set aware: an expect/actual marker in the gutter, **Go to expect/actual** (`Ctrl+Alt+B`), and "Run tests for this source set" from the command palette |
| ⚡ **Fast by design** | Incremental parsing, per-tab galley cache, near-release-speed debug builds |

<details>
<summary><b>📋 Full feature list</b> (click to expand)</summary>

**Editing**
- Multi-cursor (`Ctrl+D`), `Alt+Click` extra cursors, rectangular (block) selection & paste
- Find and replace in file (`Ctrl+F`, `Ctrl+H`, Edit > Find… / Replace…): match case, whole word, regular expressions (`$1` groups in the replacement), `Enter`/`Shift+Enter` or `F3`/`Shift+F3` to step through matches, replace one at a time or all at once (one undo step)
- Find in files (`Ctrl+Shift+F`, Edit > Find in Files…): the same three toggles, results grouped by file in the bottom dock's Search tab, unsaved edits searched as shown; a click opens the file at the match. Replace All (after a confirmation) rewrites every match: an open tab as one undo step, other files on disk. Each result also has its own button, to replace in that file or that match alone. The `…` button shows files to include and exclude (`*.java, src/main`); a result opens with its match selected
- Format Document (`Ctrl+Shift+I`), and Format on Save (Settings, off by default): by the formatter the project asks for (Prettier, Biome, Ruff, Black, StyLua, ktlint or google-java-format), else by the language server (Java, Kotlin, TypeScript, HTML, CSS, Svelte, ...). One undo step, and the caret stays on its code
- Format Selection (`Ctrl+Alt+I`): the same formatters, for the selected lines alone (those of every caret when nothing is selected), with the lines around them only where one does not hold together without the other
- Problems of the project's own linters, ESLint, Biome, Ruff, Flake8, Pylint or mypy (Settings, off by default, since it runs the project's programs): marked when a file is opened or saved, with the linter's fixes on `Alt+Enter`, for one problem or (ESLint, Biome and Ruff) the whole file
- Auto-indent, auto-closing pairs, wrap-selection, smart Home; indentation (tabs or 2/4 spaces) detected per file
- Comment toggle (`Ctrl+/`), join lines (`Ctrl+J`), move the selected lines (`Alt+↑/↓`), duplicate a line (`Alt+Shift+↑/↓`), delete lines (`Ctrl+Shift+K`), start one below or above (`Ctrl+Enter`, `Ctrl+Shift+Enter`), indent and outdent (`Ctrl+]`, `Ctrl+[`), select the line (`Ctrl+L`); copy and cut take the whole line where nothing is selected
- Move, select and delete by word (`Ctrl+←/→`, with `Shift`, `Ctrl+Backspace`, `Ctrl+Delete`) and move by page (`PageUp`, `PageDown`)
- Sort / unique / case-conversion, expand-selection by syntax node (`Ctrl+W`)
- Code completion (word, keyword, dot, live templates), code folding. Without a language server, a dot also lists the members of the JDK's and the dependencies' types (`orders.` on a `List`, `log.` of `@Slf4j`), also of one not imported yet, whose import comes with the member accepted (`Arrays.asList`), with the type arguments filled in, also those that only the arguments of a call tell (`List.of(order).`, `context.getBean(Order.class).`, `assertThat(order).`, `new Reply<>(order).` of a type of the project), and what a method gives to a lambda (`http.csrf(c -> c.`), and Java and Kotlin files of one project complete each other's types (`order.day` in Kotlin for Java's `getDay()`, and the other way round). In a Kotlin file it also lists the standard library's functions that extend the type (`orders.filter`, `name.isNotBlank`), and those of other libraries and the project's own (`repository.findByIdOrNull`, `fun Order.toDto()`), adding the import, and knows `this` in a lambda (`http { csrf { this.`). A word typed alone also lists the members it may name, inherited ones and those of a lambda's `this` included (`http { cs` for `csrf`), and a Kotlin function that takes a lambda goes in with one (`csrf { }`). A word is completed with the types of the project and its libraries, in Kotlin also with functions, and accepting one imports it (`ResponseE` for `ResponseEntity`); static methods go in after their type (`Makers.makeOrder()`). The path of an `import` is completed name by name (`java.`, `java.util.`). A type used without its import is underlined. The capitals of its words are enough for any name (`OrDt` for `OrderDto`, `gOBI` for `getOrderById`), and Alt+Enter on a name in use lists what it may be imported from, Kotlin functions called on a value (`order.toDto()`) and the `invoke` of `http { }` included. A new Java variable is offered names made from its type (`orders` for a `List<Order>`)
- Parameters of the call at the caret: typing `(` or `,`, accepting a method, or `Ctrl+Shift+Space` shows every overload, with the parameter being written underlined; `Esc` closes it. From the language server when there is one, else from the project's sources, the JDK and the dependencies, constructors that Lombok or a record adds included
- Tags, attributes and their values completed from the first character in HTML, JSX and Svelte (HTML's own also without a language server), quotes written after an attribute's `=`, entities (`&nbsp;`), tags that close themselves, and Svelte blocks closed by `{/`
- Emmet abbreviations in HTML, JSX and Svelte: `ul>li.item*3` and `Tab` (not CSS's, such as `m10`)
- Keys and values of JSON files completed and checked by their schema: the one a file names in `$schema`, or that of `package.json`, `tsconfig.json`, ESLint's, Babel's and Prettier's, which the JSON server downloads from schemastore.org. Files their programs read with comments (`tsconfig.json`, `.vscode/*.json`) may have them
- Occurrence & bracket-pair highlighting, auto-save

**Navigation & project**
- Project tree with create/rename, deleting to the system's trash, cut/copy/paste, **multi-select**, a target button that selects the open file, and files with errors (and their folders) marked in red
- Problems tab (`Ctrl+Shift+M`, or a click on the status bar's counts): the errors and warnings of every open file, and those the language server finds in the rest of the project; a click goes there
- Open Folder (`Ctrl+O`), fuzzy Go-to-File (`Ctrl+P`), Go to Line (`Ctrl+G`), recent files (`Ctrl+E`), next and previous tab (`Ctrl+Tab`, `Ctrl+Shift+Tab`), a tab by its place (`Alt+1`…`9`), left and right pane (`Ctrl+1`, `Ctrl+2`), Settings menu (`Ctrl+,`), command palette (`Ctrl+Shift+P`)
- Tabs with dirty tracking, reopen-closed (`Ctrl+Shift+T`), read-only toggle; opening another project closes the previous one's, asking about unsaved files
- A tab in a window of its own (right-click it, *Move Tab to New Window*), for a second screen; the same file open in both stays one file
- Keyboard shortcuts of your own (Settings > Keyboard Shortcuts…): every command listed with its keys, VS Code's to begin with where it has the command; click one and press the new keys, and it says which other command has them
- Minimap (View, off by default), and brackets, commas and semicolons in a color of their own (View > Color Punctuation, off by default)
- Session persistence, transparent external-change reload with conflict banner
- Integrated terminal, file history (local snapshots)
- The bottom panel (terminal, build output, problems, search, profiler) is hidden and shown again with `Ctrl+Shift+J` or the button at the right of the status bar
- Closing the window asks first while a program, a build or a terminal's command still runs

**JVM tooling**
- LSP (jdt.ls / kotlin-language-server), Maven/Gradle awareness, DAP debugger
- Build / run / test, run a single test or test class from the gutter, code-coverage overlay, Docker run, JDK registry, per-project JDK, Java language level and annotation processing (Settings ▸ Project Settings…); a build that failed because Lombok did not run offers to put the build file right and rebuild. A library that an import needs is added to the `pom.xml`, the Gradle file or its version catalog, any other one after a search of Maven Central, which runs only when you pick it
- New-project scaffolding (Maven or Gradle, **Java or Kotlin**)
- Rename a class (`F2`, or right-click > Rename Symbol) in every Java and Kotlin file at once, with its own file, the configuration that names it, and the fields, parameters and variables named after it (`someClass`). What changes is shown first, and works without a language server
- Code generation: getters/setters, constructor, `toString`, `equals`/`hashCode`, `@Override`, **Javadoc / KDoc skeletons**

**Look & feel**
- A project from elsewhere runs nothing until you trust it: no language server, build script or linter starts by itself before
- A light theme (Solarized Light) and a dark one, a font and size for the editor and another for the bottom panel (Settings > Font…, or `Ctrl`+wheel over either), zen mode (`F11`), sticky scroll
- Syntax highlighting for Java, Kotlin, Python, JavaScript, TypeScript, TSX, HTML, CSS, SCSS, Less, Svelte, Lua, Markdown, JSON, YAML, TOML, XML, `.properties`, Dockerfile, shell scripts and `.env` files; folding and sticky scroll in JSON, YAML, TOML and XML; `Ctrl+/` writes each language's own comment
- Bilingual UI (English / Português)

**Beyond the JVM**
- **Svelte**: highlighting (with `<script>`, `<style>` and `{...}` highlighted as the languages they hold), folding, `svelte-language-server`
- **Python**: highlighting, folding, Jedi language server, run a file from its `if __name__ == "__main__":` marker and pytest tests, or debug them with `debugpy`, with the project's `.venv` or another environment picked in Settings ▸ Project Settings…; new projects (plain, Flask, FastAPI)
- **JavaScript / TypeScript / TSX / HTML / CSS / SCSS / Less**: highlighting, folding, language servers (TypeScript 6 through `typescript-language-server`, TypeScript 7 through its own native `tsc --lsp`); completing a name exported by another file adds its `import`; the path of an `import` is completed with the project's folders, the names `tsconfig.json` gives them (`@/`, `$lib`), its packages, and the modules of Node (`node:fs`) and SvelteKit (`$app/state`), in a Svelte or HTML `<script>` too; Node.js programs, tests and scripts debugged; the whole project checked with its own TypeScript (Tools menu); new projects (Node, React, Svelte)
- **Lua**: highlighting (LuaLS `---@` annotations as doc comments), folding, `lua-language-server`, run a script from the ▶ beside its first statement (with the `lua` on `PATH`; a module that ends in `return` gets none), its errors clickable in the run output; LÖVE (love2d), its own extension: run a game with `love` from the ▶ beside `love.load` or with Run Project, its output streamed and its errors clickable, `love.*` completed by `lua-language-server`, and a new-project template
- **Shell scripts**: `bash-language-server`, a ▶ on the `#!` line, errors clickable in the run output. A file without an extension is known by its `#!`, in Python, Node and Lua too
- **Markdown**: highlighting, code blocks in the language they name, `marksman`
- Servers for these languages are not bundled: Settings ▸ Language Servers… installs each with a click, and shows where it was found or that it was not

</details>

### ✂️ Split-pane editing

![Split-pane editing](docs/screenshots/split-pane.png)

Split the editor with **View ▸ Split Editor** (or `Ctrl+\`). Both panes share the
one project and tab pool, but each keeps its own active tab — edit two files, or
two parts of one file, side by side.

### 🧩 Extensions

The editor core knows nothing about any one language. What a language *is* —
its grammar and highlight query, language servers, build tools, project
scaffolds, run markers, type model and code generation, imports, live
templates, doc comments, debugger support and static-analysis tools — is
**contributed** by an extension through the small `fg-extension` API
(`crates/extension`). Java, Kotlin, Spring, Maven, Gradle, Checkstyle, PMD and
SpotBugs are all one extension, [`spring-foxgarden`](https://github.com/legendaryredfox/spring-foxgarden),
compiled in today, as are `kmp-foxgarden` (Kotlin Multiplatform), `python-foxgarden` (Python) and `ts-foxgarden` (JavaScript, TypeScript, HTML and CSS) and `svelte-foxgarden` (Svelte), and `lua-foxgarden` (Lua) and `love2d-foxgarden` (LÖVE). Others load from outside the binary: put a directory
holding an `extension.toml` under `~/.local/share/foxgarden/extensions/` (the
platform's data directory on other systems). It can contribute languages
(by extension, file name or the interpreter of a `#!`), grammars, file icons, snippets, keywords, language injections, language servers the editor starts,
and analyzers run by a program the extension ships; an installed extension's own code
runs out of process, its tasks show in the command palette with their test reports
summarized, and the problems it finds in a file appear as diagnostics. With `persistent = true` its
program stays between questions (it ends after a minute without one) and may complete
what is typed in its languages. An extension that starts
processes or downloads files must declare the `process_exec` / `download_file`
capability, or it is refused. Only install extensions you trust: a grammar is
a native library and an extension's program runs with your permissions.

Manage them from the **Extensions** menu: *Manage Extensions…* lists the
built-in and installed extensions with a search field; the selected one shows
what it contributes, its permissions, its folder and, for an installed one that
did not load, why. From there you can switch an extension off, install one from
a folder holding an `extension.toml`, uninstall one, or open the extensions
folder. Changes apply on the next launch, and *Restart Now* starts it.

They can also come from an *index*, a JSON file that lists extensions. Give its
address in the same dialog (there is none to begin with, and it is asked only when
you press *Load*); those it offers join the list, and an installed one with a later
version can be updated. Each archive (`.zip` or `.tar.gz`, with the extension's folder)
is installed only if it has the checksum the index names. The index and the archives
have to be served over `https`, or by your own computer (`http://localhost`):

```json
{ "extensions": [ {
  "id": "ini-lang", "name": "INI files", "version": "0.2.0",
  "description": "Support for INI files.",
  "url": "https://example.org/ini-lang-0.2.0.zip",
  "sha256": "the archive's SHA-256, 64 hexadecimal digits"
} ] }
```

### 🛠️ Build & run

```bash
# clone — the language support is in separate projects (JVM, Kotlin Multiplatform, Python, web) that have to sit beside this one
git clone https://github.com/romulofer/foxgarden.git
git clone https://github.com/legendaryredfox/spring-foxgarden.git
git clone https://github.com/legendaryredfox/kmp-foxgarden.git
git clone https://github.com/romulofer/python-foxgarden.git
git clone https://github.com/romulofer/ts-foxgarden.git
git clone https://github.com/romulofer/svelte-foxgarden.git
git clone https://github.com/romulofer/lua-foxgarden.git
git clone https://github.com/romulofer/love2d-foxgarden.git
cd foxgarden

# run (debug builds are near-release speed for dependencies)
cargo run --release

# tests
cargo test --workspace
```

**Requirements:** a recent Rust toolchain (edition 2024). Java, Kotlin and
Spring support comes from the `spring-foxgarden` extension, which the build
expects at `../spring-foxgarden`. The editor reaches it only through its
extension API (language-server installers, debug adapters and runtimes included);
a handful of small JVM-specific UI details have not moved across yet.
Kotlin Multiplatform support is the `kmp-foxgarden` extension, expected at
`../kmp-foxgarden` (the status bar names a multiplatform file's source set).
Python is `python-foxgarden` and JavaScript, TypeScript, HTML and CSS are
`ts-foxgarden`, expected at `../python-foxgarden` and `../ts-foxgarden`; Svelte is
`svelte-foxgarden` at `../svelte-foxgarden`; Lua is `lua-foxgarden` and LÖVE
`love2d-foxgarden`, at `../lua-foxgarden` and `../love2d-foxgarden`. Java language features
need a **JDK 21+** for jdt.ls to run against (any JDK can be *targeted* per
project). Build/run and static-analysis tools are auto-detected or installable
from inside the app.

**Python, web and Lua language servers.** They are not bundled. Settings ▸ Language
Servers… installs each into FoxGarden's own cache folder, every package checked
against a pinned checksum: Jedi with pip (Python 3.10+), the web servers with npm
(Node.js 18+, or 22.22.2+ for TypeScript's), Lua's from its release. A project's own server
(`.venv/bin`, `node_modules/.bin`) goes before the installed one, which goes
before one on `PATH`; a path set in that dialog wins over all.
*Uninstall…* there deletes the installed copy, and an update deletes the version before it.
To install them yourself:

```bash
pip install jedi-language-server                                   # Python
npm install --save-dev typescript typescript-language-server       # JS/TS on TypeScript 6 or older
npm install --save-dev typescript                                  # TypeScript 7: its native tsc is the server
npm install --save-dev vscode-langservers-extracted                # HTML, CSS and JSON
npm install --save-dev svelte-language-server typescript           # Svelte
npm install --global bash-language-server                          # shell scripts
brew install lua-language-server marksman                          # Lua and Markdown (or their releases)
```

TypeScript 7 ships no `tsserver.js`, so `typescript-language-server` cannot run on
it; a project on 7 only needs `typescript` installed.

**Large projects.** On a project with many modules, right-click a folder in the
project tree and pick *Use as Language Server Root*: every language server then
works on that folder alone (marked with a dot), which keeps its indexing time
and memory to that module. Files outside it get no server features until you
pick *Reset Language Servers to Project Root*. *Use as Root of One Language
Server* scopes a single server instead, so a backend's server and a frontend's
can each work on their own folder. *Add as Root of One Language Server* gives a
server one more folder: it is started once for each, when a file in it is open. The
choice is saved in the project's `.foxgarden/project.json`.

Settings ▸ Language Servers… also takes a *memory limit per server* (none by default):
a server that uses more, with all it started, is stopped, and a message says so; and
the number of *processor cores per server* (all by default; Linux and Windows), so that
indexing leaves the others free.

### 🗂️ Project layout

| Crate | What it holds |
|---|---|
| `crates/core` | The editor model with no UI: documents, undo, diff and blame, git, drafts, Docker, project and session state |
| `crates/syntax` | Incremental tree-sitter parsing, highlighting, folding, bracket matching and the code model |
| `crates/extension` | `fg-extension`, the API an extension implements, and the registry that holds what extensions contribute |
| `crates/languages` | Which extensions this build ships with (JVM, Kotlin Multiplatform, Python, web, Svelte, Lua, LÖVE) |
| `crates/i18n` | UI strings in Portuguese and English; a missing translation is a compile error |
| `crates/app` | The `egui` application: panes, tabs, menus, the terminal, the debugger and the palette |
| `crates/test-support` | Temporary-directory fixtures shared by the tests |

### 📈 Status

Actively developed on `main`. The editor core, the JVM tooling above and the
extensions for Kotlin Multiplatform, Python, the web stack, Svelte and Lua are
shipped and working. The editor core is language-agnostic: every language is an
extension, and extensions can be loaded from disk with their capabilities
enforced. Contributions and issues welcome. 🙌

### 📄 License

[MIT](LICENSE) © Rômulo Fernandes Evangelista

---

## 🇧🇷 Português

### O que é?

FoxGarden é uma IDE desktop nativa que se cobra o mesmo padrão do
[Zed](https://zed.dev) em **tempo de inicialização, latência de digitação e
uso de recursos em repouso** — sem Electron, sem JVM para subir o próprio editor.
O núcleo não conhece nenhuma linguagem: cada uma é uma extensão. Java e Kotlin
com Spring Boot são as mais completas (conhecimento de Maven/Gradle, depurador,
análise estática); Python, JavaScript / TypeScript, HTML / CSS, Svelte e Lua vêm
com realce e language servers de verdade, e outras podem ser carregadas do disco. 🚀

> 💡 O editor é Rust puro ([`egui`](https://github.com/emilk/egui) +
> [`tree-sitter`](https://tree-sitter.github.io) + [`ropey`](https://github.com/cessen/ropey)).
> A inteligência de linguagem vem de ferramentas reais que ele controla fora do
> processo (jdt.ls, kotlin-language-server, Jedi, `typescript-language-server`,
> `lua-language-server`, Maven/Gradle, DAP, Checkstyle/PMD/SpotBugs).

### ✨ Destaques

| | |
|---|---|
| 🧠 **Inteligência de linguagem** | Diagnósticos, hover, ir-para-definição, referências, renomear, **correção rápida (Alt+Enter)**, que também adiciona o Lombok ou um starter do Spring Boot que falte ao `pom.xml`/`build.gradle`, e espiar — via jdt.ls & kotlin-language-server, mais Jedi (Python), `typescript-language-server` / o `tsc` nativo do TypeScript 7 (JS/TS) e os servidores HTML, CSS e JSON do VS Code |
| ▶ **Marcadores de execução** | Um ▶ ao lado de um `main` o executa, com os argumentos e variáveis da configuração de execução dele, se houver uma (Executar > Configuração escolhe a que `Ctrl+F5` e `F5` usam; uma configuração também pode executar alguns ou todos os testes, com variáveis e, na JVM, argumentos da VM próprios, ou uma tarefa da ferramenta de build, como `clean verify`, `bootRun` ou `run build`, com o resumo dos testes que ela executou, inclusive os de integração, no Maven e no Gradle); ao lado de uma classe de teste ou de um único método `@Test`, executa só aquele, via Maven ou Gradle. Um arquivo Python com guarda `__main__` roda com o ambiente virtual do projeto, e um teste ou classe de teste pytest roda por ele, terminando com um resumo de aprovados e reprovados. Um arquivo JavaScript ou TypeScript com guarda `require.main === module` ou `import.meta.main` roda com o `node` (`bun` num projeto Bun), um teste ou grupo do Jest, Vitest, Bun ou `node:test` roda sozinho pelo seu ▶ e termina com o mesmo resumo, cada script do `package.json` é uma tarefa da paleta executada via npm, pnpm, Yarn ou Bun, e Executar Projeto (`Ctrl+F5`) executa o script `dev`, `start` ou `serve` dele, ou o do único membro do workspace que tenha um. Um endereço web na saída, como o de um servidor de desenvolvimento, abre no navegador com um clique. Um arquivo Python, JavaScript, TypeScript ou Lua não precisa de guarda nem de arquivo de projeto: Executar ▸ Executar Arquivo, também no menu da aba, o executa como está, e em uma pasta sem ferramenta de build `Ctrl+F5` executa o que está na tela. `Ctrl+Shift+F5` repete a última execução ou teste, e um botão acima do log executa de novo só os testes que falharam (Maven, Gradle, pytest, Jest, Vitest, Playwright, Bun, `node:test` e busted) |
| 📦 **Consciente do build** | Resolução de classpath Maven & Gradle e detecção da versão de Java do projeto; compilar / executar / testar pelo menu Executar |
| 🐞 **Depurador** | Clique com o botão direito em um ▶ Java ou Kotlin para depurar aquele `main`, classe de teste ou teste; breakpoints, mantidos entre sessões (clique com o botão direito em um para pausar só quando uma condição for verdadeira ou na n-ésima passagem, ou para imprimir uma mensagem em vez de pausar), pausa onde uma exceção é lançada (Executar > Pausar em Exceções: as não capturadas e, se quiser, as capturadas), pilha de chamadas (um clique em um frame mostra as variáveis dele, inclusive no código-fonte de bibliotecas), variáveis expansíveis, o valor de uma variável ao passar o mouse sobre ela no editor (inclusive campos `static` em Java), expressões, com autocompletar, avaliadas na hora ou observadas a cada pausa e stepping via Debug Adapter Protocol (`F5`, `F9`, `F10`, `F11`, como no VS Code), com a saída do programa na aba de compilação. Em Kotlin, breakpoints aceitam contagem de passagens, mas não condição nem mensagem, e expressões são variáveis e suas propriedades. Arquivos Python e testes pytest são depurados do mesmo jeito, com o `debugpy` do ambiente do projeto, e também JavaScript e TypeScript no Node.js (um arquivo, um teste, um script do `package.json`), com o `vscode-js-debug`, instalado na primeira vez. Nos dois casos, os programas que o depurado inicia também pausam |
| 🌱 **Consciente de Spring** | Mapa de endpoints, autocomplete de `application.properties`/`.yml`, completar anotações do Spring e do Lombok com auto-import; um mapa dos beans do projeto, qual vai para onde, em lista e em grafo (Ferramentas > Mapa de Componentes) |
| 🔀 **Git embutido** | Marcadores de diff, blame na linha, stage / commit / push, stage por hunk |
| 🔎 **Análise estática** | Checkstyle, PMD & SpotBugs — instalados e desinstalados de dentro do app |
| ✂️ **Edição em painéis** | Dois painéis lado a lado sobre um projeto, cada um com suas abas |
| 🧩 **Baseado em extensões** | Java, Kotlin, Spring, Maven & Gradle; Kotlin Multiplatform; Python; JavaScript / TypeScript / HTML / CSS; Svelte; e Lua com LÖVE são, cada um, uma extensão atrás de uma API pequena — o núcleo do editor não depende de linguagem |
| 🎯 **Kotlin Multiplatform** | Consciente de source sets: marcador expect/actual no gutter, **Ir para expect/actual** (`Ctrl+Alt+B`) e "Executar testes deste source set" pela paleta de comandos |
| ⚡ **Rápido por projeto** | Parsing incremental, cache de galley por aba, builds de debug em velocidade quase-release |

<details>
<summary><b>📋 Lista completa de recursos</b> (clique para expandir)</summary>

**Edição**
- Multi-cursor (`Ctrl+D`), cursores extras com `Alt+Click`, seleção/colagem retangular (bloco)
- Localizar e substituir no arquivo (`Ctrl+F`, `Ctrl+H`, Editar > Localizar… / Substituir…): diferenciar maiúsculas, palavra inteira, expressões regulares (grupos `$1` na substituição), `Enter`/`Shift+Enter` ou `F3`/`Shift+F3` para percorrer as ocorrências, substituir uma a uma ou todas de uma vez (um só passo de desfazer)
- Localizar nos arquivos (`Ctrl+Shift+F`, Editar > Localizar nos Arquivos…): as mesmas três opções, resultados agrupados por arquivo na aba Pesquisa do painel inferior, alterações não salvas pesquisadas como aparecem; um clique abre o arquivo na ocorrência. Substituir Tudo (após confirmação) reescreve cada ocorrência: uma aba aberta como um passo de desfazer, os demais arquivos no disco. Cada resultado também tem um botão próprio, para substituir só naquele arquivo ou só naquela ocorrência. O botão `…` mostra os arquivos a incluir e excluir (`*.java, src/main`); um resultado abre com a ocorrência selecionada
- Formatar Documento (`Ctrl+Shift+I`) e Formatar ao Salvar (Configurações, desligado por padrão): pelo formatador que o projeto pede (Prettier, Biome, Ruff, Black, StyLua, ktlint ou google-java-format) ou, sem um, pelo language server (Java, Kotlin, TypeScript, HTML, CSS, Svelte, ...). Um único passo de desfazer, e o cursor continua no mesmo código
- Formatar Seleção (`Ctrl+Alt+I`): os mesmos formatadores, só para as linhas selecionadas (as de cada cursor, sem seleção), com as linhas em volta apenas quando uma não se sustenta sem a outra
- Problemas dos linters do próprio projeto, ESLint, Biome, Ruff, Flake8, Pylint ou mypy (Configurações, desligado por padrão, pois executa programas do projeto): marcados ao abrir ou salvar um arquivo, com as correções do linter em `Alt+Enter`, para um problema ou (ESLint, Biome e Ruff) para o arquivo inteiro
- Auto-indentação, fechamento automático de pares, envolver seleção, Home inteligente; indentação (tabs ou 2/4 espaços) detectada por arquivo
- Alternar comentário (`Ctrl+/`), juntar linhas (`Ctrl+J`), mover as linhas selecionadas (`Alt+↑/↓`), duplicar uma linha (`Alt+Shift+↑/↓`), excluir linhas (`Ctrl+Shift+K`), começar uma abaixo ou acima (`Ctrl+Enter`, `Ctrl+Shift+Enter`), recuar e remover recuo (`Ctrl+]`, `Ctrl+[`), selecionar a linha (`Ctrl+L`); copiar e recortar levam a linha inteira quando nada está selecionado
- Mover, selecionar e apagar por palavra (`Ctrl+←/→`, com `Shift`, `Ctrl+Backspace`, `Ctrl+Delete`) e mover por página (`PageUp`, `PageDown`)
- Ordenar / únicas / conversão de caixa, expandir seleção por nó de sintaxe (`Ctrl+W`)
- Completar código (palavra, keyword, ponto, live templates), dobramento de código. Sem language server, o ponto também lista os membros dos tipos do JDK e das dependências (`orders.` em um `List`, `log.` do `@Slf4j`), com os argumentos de tipo preenchidos, inclusive os que só os argumentos de uma chamada dizem (`List.of(order).`, `context.getBean(Order.class).`, `assertThat(order).`, `new Reply<>(order).` de um tipo do projeto), e o que um método passa a um lambda (`http.csrf(c -> c.`), e os arquivos Java e Kotlin de um mesmo projeto completam os tipos uns dos outros (`order.day` em Kotlin para o `getDay()` do Java, e vice-versa). Em um arquivo Kotlin ele também lista as funções da biblioteca padrão que estendem o tipo (`orders.filter`, `name.isNotBlank`), e as de outras bibliotecas e do próprio projeto (`repository.findByIdOrNull`, `fun Order.toDto()`), adicionando o import, e sabe o que é `this` em um lambda (`http { csrf { this.`). Uma palavra digitada sozinha também lista os membros que ela pode nomear, inclusive os herdados e os do `this` de um lambda (`http { cs` para `csrf`), e uma função Kotlin que recebe um lambda entra já com ele (`csrf { }`). Uma palavra é completada com os tipos do projeto e das bibliotecas, em Kotlin também com funções, e aceitar um deles o importa (`ResponseE` para `ResponseEntity`). O caminho de um `import` é completado nome a nome (`java.`, `java.util.`). Para qualquer nome bastam as maiúsculas das palavras (`OrDt` para `OrderDto`, `gOBI` para `getOrderById`), e Alt+Enter em um nome já usado lista de onde ele pode ser importado, inclusive funções Kotlin chamadas em um valor (`order.toDto()`) e o `invoke` de `http { }`. Uma nova variável Java recebe sugestões de nome feitas a partir do tipo (`orders` para um `List<Order>`)
- Parâmetros da chamada no cursor: digitar `(` ou `,`, aceitar um método ou `Ctrl+Shift+Space` mostra todas as sobrecargas, com o parâmetro que está sendo escrito sublinhado; `Esc` fecha. Vêm do language server quando há um, senão dos fontes do projeto, do JDK e das dependências, inclusive os construtores que o Lombok ou um record adiciona
- Tags, atributos e valores completados desde o primeiro caractere em HTML, JSX e Svelte (os do próprio HTML também sem language server), aspas escritas depois do `=` de um atributo, entidades (`&nbsp;`), tags que se fecham sozinhas, e blocos do Svelte fechados por `{/`
- Abreviações Emmet em HTML, JSX e Svelte: `ul>li.item*3` e `Tab` (não as de CSS, como `m10`)
- Chaves e valores de arquivos JSON completados e verificados pelo schema: o que o arquivo indica em `$schema`, ou o do `package.json`, `tsconfig.json`, do ESLint, do Babel e do Prettier, que o servidor de JSON baixa de schemastore.org. Arquivos que seus programas leem com comentários (`tsconfig.json`, `.vscode/*.json`) podem tê-los
- Destaque de ocorrências e de pares de parênteses, salvamento automático

**Navegação & projeto**
- Árvore do projeto com criar/renomear, excluir para a lixeira do sistema, recortar/copiar/colar, **multisseleção**, um botão de alvo que seleciona o arquivo aberto, e arquivos com erro (e suas pastas) marcados em vermelho
- Aba Problemas (`Ctrl+Shift+M`, ou um clique nas contagens da barra de status): os erros e avisos de cada arquivo aberto, e os que o servidor de linguagem encontra no resto do projeto; um clique leva até lá
- Abrir Pasta (`Ctrl+O`), ir-para-arquivo fuzzy (`Ctrl+P`), Ir para Linha (`Ctrl+G`), arquivos recentes (`Ctrl+E`), aba seguinte e anterior (`Ctrl+Tab`, `Ctrl+Shift+Tab`), uma aba pela posição (`Alt+1`…`9`), painel esquerdo e direito (`Ctrl+1`, `Ctrl+2`), menu Configurações (`Ctrl+,`), paleta de comandos (`Ctrl+Shift+P`)
- Abas com controle de alterações, reabrir fechada (`Ctrl+Shift+T`), alternar somente-leitura; abrir outro projeto fecha as do anterior, perguntando sobre arquivos não salvos
- Uma aba em janela própria (clique com o botão direito nela, *Mover Aba para Nova Janela*), para um segundo monitor; o mesmo arquivo aberto nas duas continua sendo um só
- Atalhos de teclado a seu gosto (Configurações > Atalhos de Teclado…): cada comando com suas teclas, a princípio as do VS Code onde ele tem o comando; clique em um e pressione as novas, e ele diz que outro comando já as usa
- Minimapa (Exibir, desligado por padrão), e parênteses, vírgulas e ponto e vírgulas com cor própria (Exibir > Colorir Pontuação, desligado por padrão)
- Persistência de sessão, recarga transparente de alteração externa com banner de conflito
- Terminal integrado, histórico de arquivo (snapshots locais)
- O painel inferior (terminal, saída da compilação, problemas, pesquisa, profiler) é ocultado e mostrado de novo com `Ctrl+Shift+J` ou pelo botão à direita na barra de status
- Fechar a janela pergunta antes enquanto um programa, uma compilação ou um comando do terminal ainda executa

**Ferramental JVM**
- LSP (jdt.ls / kotlin-language-server), consciência Maven/Gradle, depurador DAP
- Compilar / executar / testar, executar um único teste ou classe de teste pelo gutter, cobertura de código, execução Docker, registro de JDKs, e JDK, nível da linguagem Java e processamento de anotações por projeto (Configurações ▸ Configurações do Projeto…); um build que falhou porque o Lombok não rodou oferece corrigir o arquivo de build e recompilar. Uma biblioteca de que um import precisa é adicionada ao `pom.xml`, ao arquivo do Gradle ou ao catálogo de versões dele, e qualquer outra depois de uma busca no Maven Central, feita só quando você a escolhe
- Scaffolding de novo projeto (Maven ou Gradle, **Java ou Kotlin**)
- Geração de código: getters/setters, construtor, `toString`, `equals`/`hashCode`, `@Override`, **esqueletos de Javadoc / KDoc**

**Aparência**
- Um projeto vindo de fora não executa nada até você confiar nele: nenhum language server, script de build ou linter inicia sozinho antes disso
- Um tema claro (Solarized Light) e um escuro, uma fonte e um tamanho para o editor e outros para o painel inferior (Configurações > Fonte…, ou `Ctrl`+roda do mouse sobre cada um), modo zen (`F11`), rolagem fixa
- Realce de sintaxe para Java, Kotlin, Python, JavaScript, TypeScript, TSX, HTML, CSS, SCSS, Less, Svelte, Lua, Markdown, JSON, YAML, TOML, XML, `.properties`, Dockerfile, shell scripts e arquivos `.env`; dobra de código e sticky scroll em JSON, YAML, TOML e XML; `Ctrl+/` usa o comentário de cada linguagem
- Interface bilíngue (English / Português)

**Além da JVM**
- **Svelte**: realce (com `<script>`, `<style>` e `{...}` realçados como a linguagem que contêm), dobramento, `svelte-language-server`
- **Python**: realce, dobramento, language server Jedi, executar um arquivo pelo marcador de `if __name__ == "__main__":` e testes pytest, ou depurá-los com o `debugpy`, com o `.venv` do projeto ou outro ambiente escolhido em Configurações ▸ Configurações do Projeto…; novos projetos (simples, Flask, FastAPI)
- **JavaScript / TypeScript / TSX / HTML / CSS / SCSS / Less**: realce, dobramento, language servers (TypeScript 6 via `typescript-language-server`, TypeScript 7 pelo próprio `tsc --lsp` nativo); completar um nome exportado por outro arquivo adiciona o `import`; o caminho de um `import` é completado com as pastas do projeto, os nomes que o `tsconfig.json` dá a elas (`@/`, `$lib`), os pacotes e os módulos do Node (`node:fs`) e do SvelteKit (`$app/state`), também no `<script>` de Svelte e HTML; programas, testes e scripts do Node.js depurados; o projeto inteiro verificado com o próprio TypeScript dele (menu Ferramentas); novos projetos (Node, React, Svelte)
- **Lua**: realce (anotações `---@` do LuaLS como comentários de documentação), dobramento, `lua-language-server`, executar um script pelo ▶ ao lado da primeira instrução (com o `lua` do `PATH`; um módulo que termina em `return` não tem marcador), com os erros clicáveis na saída; LÖVE (love2d), uma extensão própria: executar um jogo com o `love` pelo ▶ ao lado de `love.load` ou por Executar Projeto, com a saída em tempo real e os erros clicáveis, `love.*` completado pelo `lua-language-server` e um modelo de novo projeto
- **Shell scripts**: `bash-language-server`, um ▶ na linha do `#!`, erros clicáveis na saída. Um arquivo sem extensão é reconhecido pelo `#!`, também em Python, Node e Lua
- **Markdown**: realce, blocos de código na linguagem que indicam, `marksman`
- Os servidores dessas linguagens não vêm embutidos: Configurações ▸ Language Servers… instala cada um com um clique, e mostra onde ele foi encontrado ou que não foi

</details>

### ✂️ Edição em painéis

![Edição em painéis](docs/screenshots/split-pane.png)

Divida o editor com **Exibir ▸ Dividir Editor** (ou `Ctrl+\`). Os dois painéis
compartilham o mesmo projeto e conjunto de abas, mas cada um mantém sua aba ativa
— edite dois arquivos, ou duas partes do mesmo arquivo, lado a lado.

### 🧩 Extensões

O núcleo do editor não sabe nada sobre uma linguagem específica. O que uma
linguagem *é* — gramática e query de realce, language servers, ferramentas de
build, scaffolds de projeto, marcadores de execução, modelo de tipos e geração
de código, imports, live templates, comentários de documentação, suporte a
depurador e ferramentas de análise estática — é **contribuído** por uma
extensão através da pequena API `fg-extension` (`crates/extension`). Java,
Kotlin, Spring, Maven, Gradle, Checkstyle, PMD e SpotBugs são uma única
extensão, o [`spring-foxgarden`](https://github.com/legendaryredfox/spring-foxgarden),
compilada junto por enquanto, assim como `kmp-foxgarden` (Kotlin Multiplatform), `python-foxgarden` (Python) e `ts-foxgarden` (JavaScript, TypeScript, HTML e CSS) e `svelte-foxgarden` (Svelte), e `lua-foxgarden` (Lua) e `love2d-foxgarden` (LÖVE). Outras carregam de fora do binário: coloque um
diretório com um `extension.toml` em `~/.local/share/foxgarden/extensions/` (o
diretório de dados da plataforma em outros sistemas). Ele pode contribuir
linguagens (por extensão, nome de arquivo ou o interpretador de um `#!`), gramáticas, ícones, snippets, palavras-chave, injeções de linguagem, language servers que
o editor inicia e analisadores executados por um programa que a extensão traz; o código de uma
extensão instalada roda fora do processo, as tarefas dela aparecem na paleta de
comandos com os relatórios de teste resumidos, e os problemas que ela encontra
em um arquivo viram diagnósticos. Com `persistent = true` o programa dela continua
entre as perguntas (termina após um minuto sem nenhuma) e pode completar o que se
digita nas linguagens dela. Uma extensão que inicia processos ou baixa arquivos precisa declarar a
capacidade `process_exec` / `download_file`, senão é recusada. Instale só
extensões confiáveis: uma gramática é uma biblioteca nativa e o programa de uma
extensão roda com as suas permissões.

Gerencie-as no menu **Extensões**: *Gerenciar Extensões…* lista as extensões
embutidas e as instaladas, com um campo de busca; a selecionada mostra o que ela
contribui, suas permissões, sua pasta e, para uma instalada que não carregou, o
motivo. Dali dá para desativar uma extensão, instalar uma a partir de uma pasta
com um `extension.toml`, desinstalar uma ou abrir a pasta de extensões. As
mudanças valem a partir da próxima inicialização, e *Reiniciar Agora* reinicia.

Elas também podem vir de um *índice*, um arquivo JSON que lista extensões. Informe o
endereço dele no mesmo diálogo (não há nenhum de início, e ele só é consultado quando
você clica em *Carregar*); as que ele oferece entram na lista, e uma instalada com
versão mais nova pode ser atualizada. Cada arquivo (`.zip` ou `.tar.gz`, com a pasta da
extensão) só é instalado se tiver o checksum que o índice informa. O índice e os
arquivos precisam ser servidos por `https`, ou pelo seu próprio computador
(`http://localhost`):

```json
{ "extensions": [ {
  "id": "ini-lang", "name": "Arquivos INI", "version": "0.2.0",
  "description": "Suporte a arquivos INI.",
  "url": "https://example.org/ini-lang-0.2.0.zip",
  "sha256": "o SHA-256 do arquivo, 64 dígitos hexadecimais"
} ] }
```

### 🛠️ Compilar & executar

```bash
# clonar — o suporte às linguagens está em projetos à parte (JVM, Kotlin Multiplatform, Python, web) que precisam ficar ao lado deste
git clone https://github.com/romulofer/foxgarden.git
git clone https://github.com/legendaryredfox/spring-foxgarden.git
git clone https://github.com/legendaryredfox/kmp-foxgarden.git
git clone https://github.com/romulofer/python-foxgarden.git
git clone https://github.com/romulofer/ts-foxgarden.git
git clone https://github.com/romulofer/svelte-foxgarden.git
git clone https://github.com/romulofer/lua-foxgarden.git
git clone https://github.com/romulofer/love2d-foxgarden.git
cd foxgarden

# executar (builds de debug rodam dependências em velocidade quase-release)
cargo run --release

# testes
cargo test --workspace
```

**Requisitos:** uma toolchain Rust recente (edição 2024). O suporte a Java,
Kotlin e Spring vem do extension `spring-foxgarden`, que o build espera em
`../spring-foxgarden`. O editor só a alcança pela API de extensões (inclusive
instaladores de language server, adaptadores de depuração e runtimes); alguns
pequenos detalhes de interface específicos da JVM ainda não foram movidos.
O suporte a Kotlin Multiplatform é a extensão `kmp-foxgarden`, esperada em
`../kmp-foxgarden` (a barra de status mostra o source set de um arquivo multiplataforma).
Python é o `python-foxgarden` e JavaScript, TypeScript, HTML e CSS são o
`ts-foxgarden`, esperados em `../python-foxgarden` e `../ts-foxgarden`; Svelte é o
`svelte-foxgarden`, em `../svelte-foxgarden`; Lua é o `lua-foxgarden` e LÖVE o
`love2d-foxgarden`, em `../lua-foxgarden` e `../love2d-foxgarden`. Recursos de Java exigem
um **JDK 21+** para o jdt.ls rodar (qualquer JDK pode ser *alvo* por projeto). As
ferramentas de build/run e análise estática são detectadas automaticamente ou
instaláveis de dentro do app.

**Language servers de Python, da web e de Lua.** Eles não vêm embutidos.
Configurações ▸ Language Servers… instala cada um na pasta de cache do próprio
FoxGarden, com cada pacote conferido por um checksum fixado: o Jedi com pip (Python
3.10+), os da web com npm (Node.js 18+, ou 22.22.2+ para o do TypeScript), o de Lua a partir da
release dele. O servidor do projeto (`.venv/bin`, `node_modules/.bin`) vem antes do
instalado, que vem antes do que está no `PATH`; um caminho definido nesse diálogo
vale mais que todos. *Desinstalar…*, ali mesmo, apaga a cópia instalada, e uma atualização
apaga a versão anterior. Para instalar você mesmo:

```bash
pip install jedi-language-server                                   # Python
npm install --save-dev typescript typescript-language-server       # JS/TS no TypeScript 6 ou anterior
npm install --save-dev typescript                                  # TypeScript 7: o tsc nativo é o servidor
npm install --save-dev vscode-langservers-extracted                # HTML, CSS e JSON
npm install --save-dev svelte-language-server typescript           # Svelte
brew install lua-language-server                                   # Lua (ou uma release de LuaLS/lua-language-server)
```

O TypeScript 7 não traz `tsserver.js`, então o `typescript-language-server` não
roda nele; um projeto no 7 só precisa do `typescript` instalado.

**Projetos grandes.** Num projeto com muitos módulos, clique com o botão direito
numa pasta da árvore do projeto e escolha *Usar como Raiz dos Servidores de
Linguagem*: todo language server passa a trabalhar só nessa pasta (marcada com
um ponto), o que limita a indexação e a memória àquele módulo. Arquivos fora
dela ficam sem recursos do servidor até você escolher *Voltar Servidores de
Linguagem à Raiz do Projeto*. *Usar como Raiz de Um Servidor de Linguagem*
limita um servidor só, para que o do backend e o do frontend trabalhem cada um na
sua pasta. *Acrescentar como Raiz de Um Servidor de Linguagem* dá mais uma pasta a um
servidor: ele é iniciado uma vez para cada uma, quando há um arquivo dela aberto. A
escolha fica salva em `.foxgarden/project.json` do projeto.

Configurações ▸ Language Servers… também aceita um *limite de memória por servidor*
(nenhum por padrão): um servidor que usa mais, com tudo que iniciou, é parado, e uma
mensagem avisa; e o número de *núcleos do processador por servidor* (todos por padrão;
Linux e Windows), para que a indexação deixe os outros livres.

### 🗂️ Estrutura do projeto

| Crate | O que contém |
|---|---|
| `crates/core` | O modelo do editor sem UI: documentos, desfazer, diff e blame, git, rascunhos, Docker, estado de projeto e sessão |
| `crates/syntax` | Parsing incremental com tree-sitter, realce, dobramento, pares de parênteses e o modelo de código |
| `crates/extension` | `fg-extension`, a API que uma extensão implementa, e o registro do que as extensões contribuem |
| `crates/languages` | Quais extensões esta build traz (JVM, Kotlin Multiplatform, Python, web, Svelte, Lua, LÖVE) |
| `crates/i18n` | Textos da interface em português e inglês; tradução faltando é erro de compilação |
| `crates/app` | O aplicativo `egui`: painéis, abas, menus, terminal, depurador e paleta |
| `crates/test-support` | Fixtures de diretório temporário compartilhadas pelos testes |

### 📈 Status

Em desenvolvimento ativo na `main`. O núcleo do editor, o ferramental JVM acima e
as extensões de Kotlin Multiplatform, Python, stack web, Svelte e Lua já estão prontos
e funcionando. O núcleo do editor não depende de linguagem: cada linguagem é uma
extensão, e extensões podem ser carregadas do disco, com as capacidades
verificadas. Contribuições e issues são bem-vindas. 🙌

### 📄 Licença

[MIT](LICENSE) © Rômulo Fernandes Evangelista

## ☕ Support

If you find this project useful, consider supporting its development:

[![Buy Me A Coffee](https://img.shields.io/badge/Buy%20Me%20A%20Coffee-legendaryredfox-FFDD00?logo=buymeacoffee&logoColor=black)](https://buymeacoffee.com/legendaryredfox)
