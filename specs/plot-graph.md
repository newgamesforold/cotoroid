<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Plot-route graph

Implementation: `crates/cotoroid-content/src/plot/` (`model.rs` the graph, `build.rs` the builder, `reach.rs` the search and the start, `analysis.rs` the questions, the `plot.*` invariants and the summary, `export.rs` the JSON) over `crates/cotoroid-content/src/script_effects.rs` (static effects of compiled scripts). CLI: `apps/cotoroid-cli/src/content_cmd.rs` (`content plot`, `content check --all`).
Tests: `crates/cotoroid-content/tests/{script_effects,plot_graph,plot_props,plot_profile}.rs` (synthetic content only, helpers in `tests/common/mod.rs`); `apps/cotoroid-cli/tests/content_plot_cli.rs`.

The graph answers one question: **from where the game starts, which module transitions, conversations, scripts and journal states can the plot reach, and through what?** It is static and conservative in one direction only: an edge exists when content (a field, or a constant argument of an engine call) names it, and every edge that carries control is treated as traversable. It over-approximates what the player can do (no conditions are evaluated) and under-approximates what scripts can do (a name the analysis cannot compute gives no edge). Section 9 lists what it cannot see.

The graph is derived from a KotOR I install and is not content of the repository: it is built on demand, exported only under the lab's private folder, and never committed (AGENTS.md rule 1). Nothing in the code names a module, tag, resref, global, journal category or routine id of the game (rule 7): routines are found by name in the profile's `nwscript.nss` (ADR-0009), everything else comes from the content being read.

## 1. References

Pinned commits (checkouts under `<lab>/tools/`, read-only; licences in `docs/UPSTREAM.md`):

| Project | Commit | Files read |
|---|---|---|
| reone (GPL-3.0-or-later) | `9417f636f2d13c7b2f359308525009f286d765c0` | `src/libs/game/object/door.cpp` L51-53 and `trigger.cpp` L46-48 (`LinkedToModule`, `LinkedTo`, `LinkedToFlags` lowercased on load); `src/libs/game/object/module.cpp` L247-249 (`Module::onDoorClick` schedules a transition when `linkedToModule` is non-empty); `src/libs/game/object/area.cpp` L878-879 (a trigger does the same); `src/libs/game/script/routine/impl/main.cpp` L4134-4151 (`StartNewModule`: module name, waypoint, both lowercased, then `scheduleModuleTransition`); L3163 (`AddJournalQuestEntry`, declared with `{string, int, int}`) |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/module/ModuleDoor.ts` L863-865 and L1186-1193 (a door with `LinkedToModule` loads that module at `LinkedTo` when used); `src/module/ModuleTrigger.ts` L460-462 and L564-571 (the same for a trigger); `src/resource/DLGNode.ts` L255-261 and L421-426 (`Quest` / `QuestEntry` on a node call `AddJournalQuestEntry` when the node is spoken); `src/managers/JournalManager.ts` L66-75 (`AddJournalQuestEntry(tag, state, allowOverrideHigher)` sets the state of the category with that tag) |
| xoreos (GPL-3.0-or-later) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/engines/kotorbase/door.cpp` L81-87 and L147-148 (`LinkedToFlags`, `LinkedTo`, `LinkedToModule` read from the door; using it calls `moveParty(module, waypoint tag, type)`) |

**No code was ported.** The three references agree on the semantics the graph uses; the implementation is original, written from those semantics, from `specs/formats/{dlg,jrl,ncs}.md` and from the content. `docs/THIRD_PARTY.md` therefore has no row for it. The format views are `Dlg`, `Jrl`, `Git` and `Ifo`.

Semantics taken from the references:

* **Transition.** A door or trigger placed in an area is a transition if and only if its `LinkedToModule` is a non-empty resref. Names are compared lowercase. The player arrives at the waypoint whose **tag** equals `LinkedTo` in the target module (reone `_game.scheduleModuleTransition(module, linkedTo)`, xoreos `moveParty(module, linkedTo, ...)`); an empty `LinkedTo` means the module's own entry. A door or trigger with only `LinkedTo` (no module) moves the party inside the module and is not a module transition. `LinkedToFlags` is kept as an attribute only.
* **`StartNewModule(module, waypoint, ...)`** leaves the current module for `module` at the waypoint tag, same lowercase rule (reone `main.cpp` L4134).
* **Journal.** A category is named by its `Tag`; an entry by the category tag and its numeric `ID`. A DLG node with `Quest` and `QuestEntry` sets that state when it is spoken; `AddJournalQuestEntry(tag, id, ...)` sets it from a script. An entry with `End` non-zero completes the quest (`specs/formats/jrl.md`). Whether the engine compares tags exactly or ignoring case is not settled by the references: the graph looks tags up exactly first, then ignoring case.

## 2. Nodes

Every node has a string id, built only from resource names, tags, indices and global names, all lowercase except journal tags (kept as stored). Internally nodes are dense `NodeId`s numbered in creation order; the builder creates nodes in a fixed order (modules by name, objects in GIT order, scripts and conversations in the order they are first reached from them), so numbering, edges and the export are the same on every run.

| Kind | Id | Meaning | Attributes |
|---|---|---|---|
| `module` | `module:<name>` | A module. Created for every module of the install and for every name a transition mentions; only modules with an IFO are *present* (built). | |
| `area` | `area:<module>/<area>` | An area listed in the module's IFO. | |
| `object` | `obj:<module>/<kind>#<index>` | A placed object that has an event script, a conversation or a transition: `kind` is the GIT list (`creature`, `door`, `placeable`, `trigger`, `waypoint`, `store`, `sound`, `encounter`, ...), `index` its position in that list. | `kind`, `tag`, `template` |
| `transition` | `transition:<module>/<kind>#<index>` | The module transition of a door or trigger. | `flags` |
| `script` | `script:<resref>` or `script:<resref>@<module>` | A compiled script (NCS). | |
| `template` | `template:<resref>.<ext>` (`@<module>` as for scripts) | An object blueprint (UTC, UTP, UTD, UTT, UTW, UTS, UTE, UTM, UTI) that a script can create. | |
| `dialogue` | `dlg:<resref>` or `dlg:<resref>@<module>` | A conversation. | `resref` |
| `dialogue-node` | `<dlg id>#e<i>` / `#r<i>` | Entry *i* (NPC line) or reply *i* (PC line) of the conversation. No text is stored. | `quest`, `quest_entry` |
| `journal-category` | `journal:<tag>` | A category of the journal (`global.jrl`). | |
| `journal-entry` | `journal:<tag>#<id>` | An entry of a category. | `end` |
| `global` | `global:<name>` | A global variable, named by a constant argument of a global get/set. Number, boolean and string globals share one namespace per name. | `name` |
| `global-value` | `global:<name>=<value>` | A constant value written to, or compared with, a global. | |
| `local` | `local:<tag>#<index>` | A local variable slot of the object with a constant tag. | |

**Context and the `@module` suffix.** A resource name in a script or a conversation is resolved in the resource stack of the module in which it runs (ADR-0007 layer 2): a module's own capsule (`.mod` / `_s.rim`) may carry a script or conversation with the same resref as the game's, and it then wins in that module only. The builder therefore resolves every reference in the module being built, and gives the resource an `@<module>` id only when the winner is one of that module's own capsule or LIPS layers. Everything else (override, game archives) is one shared node. Two modules that run the same shared script share its node, which is what lets a setter in one module be reached from another.

## 3. Edges

An edge is `(from, kind, to, label)`; the label is an annotation that takes part in the identity. The edge set is sorted and has no duplicates. The **control** kinds (`propagates()`) carry the plot from source to target and are what reachability follows; the **data** kinds record reads and writes and never propagate.

| Kind | Control | From -> to | Label |
|---|---|---|---|
| `contains` | yes | module -> area, area -> object | |
| `transition` | yes | door or trigger object -> its transition node | |
| `leads-to` | yes | transition -> target module | entry waypoint tag |
| `starts-module` | yes | script -> module (`StartNewModule`, constant name) | waypoint tag |
| `runs-script` | yes | module, area, object, dialogue or node -> script; script -> script (`ExecuteScript` with a constant name) | the event slot (`OnEnter`, `Mod_OnModLoad`, `ScriptHeartbeat`, ...), the dialogue role (`action`, `end`, `abort`, `condition start[i]`, `condition link[j]`), or `execute` |
| `starts-dialogue` | yes | object -> dialogue (`Conversation` field); script -> dialogue (`ActionStartConversation` / `BeginConversation` with a constant resref) | `conversation` or `script` |
| `creates` | yes | script -> template (`CreateObject`, `AddAvailableNPCByTemplate` with a constant resref) | |
| `next` | yes | dialogue -> starting entries, entry -> reply, reply -> entry | `start`, `start if <script>`, `if <script>`, or empty |
| `sets-journal` | yes | dialogue node -> journal entry (`Quest`/`QuestEntry`); script -> journal entry (`AddJournalQuestEntry`, constant tag and id); script -> category (a constant tag, a dynamic entry) | `dialogue`, `script`, `dynamic-entry` |
| `removes-journal` | no | script -> category (`RemoveJournalQuestEntry`) | |
| `reads-journal` | no | script -> category (`GetJournalEntry`) | |
| `writes-global` | no | script -> global or global-value (`SetGlobalNumber`, `SetGlobalBoolean`, `SetGlobalString`) | `=<value>` for a constant value, `dynamic` |
| `reads-global` | no | script -> global or global-value (`GetGlobalNumber`, `GetGlobalBoolean`, `GetGlobalString`) | the comparison the script makes with it (`==3`, `>0`) when the instruction stream shows one |
| `value-of` | no | global-value -> global | |
| `writes-local`, `reads-local` | no | script -> local (`SetLocal*`, `GetLocal*` on an object with a constant tag and a constant index) | |

**Structure that gives the edges.**

* Module: the IFO event slots (`Mod_On*`), the area list. Area: the ARE and GIT event slots (`On*`, `Script*`), the objects of the GIT lists. Object: the event slots of the GIT instance and of its blueprint (instance first, then blueprint slots not already seen), the `Conversation` resref, and, for doors and triggers, the transition.
* Conversation: each node's action script, each link's `Active` condition script, and the header's end and abort scripts; links give the `next` edges; `Quest`/`QuestEntry` give `sets-journal`.
* Script: `script_effects` (section 8) gives, per call of a routine of interest, its constant arguments; the builder turns each into the edges above.
* Conversations that no object starts (found in the global layers) are built too, as nodes with no incoming control edge. Their setters are then *unattached* (section 6).

A condition script is a `runs-script` edge from the node that carries it and a source of `reads-*` edges; it does not guard the `next` edge in the analysis: **conditions are annotations, never evaluated**.

## 4. Building

`build_graph(source, registry, profile)` visits every module of the install in name order. For each it enters the module's resource stack (`ModuleSwitch::enter`, the same layering the game uses), reads the IFO, the areas' ARE and GIT, and builds the module, area and object nodes; scripts, templates and conversations are queued and processed once per (resource, module-context). Anything a name points at that the stack cannot resolve is counted (`scripts.unresolved_refs`, `templates.unresolved_refs`, ...) and gives no node. The `nwscript.nss` of the profile (stack with no module loaded) gives the `ActionRegistry`; its fingerprint is recorded in the graph.

Counters (`PlotGraph::counters`) and `notes` record what was skipped, so a count that looks low can be traced to a reason.

## 5. The start

**The start is not stored in content.** The engine, not a module's data, begins a new game, and the references hard-code their first module; this implementation must not. The start is therefore *derived from the module graph*, never named in code:

1. The module graph has an edge `A -> B` when something in A's own closure (every node reachable from A through control edges without passing through another module) leads to B.
2. A **root** is a present module that no other module leads to, that no script names as a string constant (`module_mentions`: a computed or looked-up module name puts the player there from outside the graph), and that leads somewhere.
3. The default start is **every root** (`how` = "every root of the module graph"). The plot can begin or resume in any of them; the report lists each root and the number of modules it can reach.
4. `--from <module>` (CLI) starts from exactly one named module. This is the way to ask what is reachable from the first module of the game once that module is named; the answer is then stricter.
5. If no module is a root, the first module by name that leads somewhere is used, and the report says so.

## 6. Reachability and the questions

Reachability is a breadth-first search from the start module nodes over control edges in sorted order, so every reached node has a shortest **evidence chain** (the list of `(from, kind, label, to)` steps) that is identical on every run. `content plot why <tag> <id>` prints it, ids only.

* A **module** is reachable if the search reaches its node.
* A **journal entry** is reachable if some setter (a node with a constant `sets-journal` edge into it) is reached. A **category's end state** is reachable if any `End` entry of it is.
* An entry with no constant setter is classified:
  * `setter-in-unreachable-module`: some setter is in the closure of a module that is not reachable;
  * `setter-unattached`: a setter exists, no reachable path leads to it, and no module's content runs it (a conversation nobody starts, a script nothing runs);
  * `setter-only-dynamic` (`SetterOnlyBehindDynamicArguments`): there is no constant setter, but a script calls `AddJournalQuestEntry` with a non-constant tag or entry that could be this one (a constant entry id narrows it to entries with that id);
  * `no-setter`: none of the above.
* A **global** is *read without a writer* if a script reads it and no script writes it (any value, any constant or dynamic write). A global written and never read is reported, but is not an invariant.

## 7. Invariants

Added to `content check --all` (same report format as the DLG invariants; scope `(plot)`). Each is recorded per item; the table width is 32 characters.

| Id | Item | Passes when |
|---|---|---|
| `plot.journal.end_reachable` | each category with an `End` entry | some end entry is reachable (a failure carries the reason name) |
| `plot.journal.entry_has_setter` | each journal entry | some constant setter exists anywhere in the graph |
| `plot.modules.reachable` | each present module | reachable from the start |
| `plot.globals.read_has_writer` | each global some script reads | some script writes it |
| `plot.transitions.target_exists` | each (transition, target module) | the target module is in the install (a door into a module the install lacks fails) |

K1CP may legitimately fail some of these. The results are recorded and compared between profiles; content is never changed to make them pass.

## 8. Static script effects

`script_effects::analyze` is a small abstract interpreter over a decoded `Ncs` (`Ncs::basic_blocks`, `Ncs::subroutines`). It models the stack as one abstract value per 4-byte cell:

* Stack depth is exact in each subroutine (a first pass computes the net effect of every callee; a callee whose effect cannot be computed is *opaque* and its callers' depth is unknown, counted with a reason).
* A value is a constant (`int`, `float`, `string`, object literal, an object looked up by constant tag, the module), a small set of constants (at joins: at most 32 alternatives), or unknown with a reason (`unresolved`, `computed`, `engine-call`, `script-global`, `parameter`).
* `CPTOPSP` copies follow the cell that was written; `MOVSP`, `CPDOWNSP`, arithmetic, comparison and logic instructions update the model; `SAVEBP` and `CPTOPBP` model the script's global variables; the compiler's never-taken `||` jump is recognised and does not corrupt the join.
* A comparison the script applies to a global read (`GetGlobalNumber(...) == 3`) is attached to the read as an annotation.
* The block a `STORE_STATE` stores (the action of `DelayCommand`, `AssignCommand`, `ActionDoCommand`) starts from the stack at the `STORE_STATE`.
* A subroutine parameter is resolved across the call sites of the subroutine; differing callers give a constant set.
* A loop header starts from "unknown".

A routine is identified by **name**, through `ActionRegistry` (`cotoroid-ncs`, from the profile's `nwscript.nss`); a name the registry lacks is skipped. Routines of interest and the argument slots that matter:

| Routine(s) | Kind | Arguments |
|---|---|---|
| `GetGlobalNumber`, `GetGlobalBoolean`, `GetGlobalString` | global read | name |
| `SetGlobalNumber`, `SetGlobalBoolean`, `SetGlobalString` | global write | name, value |
| `AddJournalQuestEntry` | journal add | tag, entry id |
| `RemoveJournalQuestEntry`, `GetJournalEntry` | journal remove / get | tag |
| `StartNewModule` | start module | module, waypoint |
| `ExecuteScript` | execute | script name |
| `CreateObject`, `AddAvailableNPCByTemplate` | create | template resref |
| `GivePlotXP` | plot XP | tag |
| `GetLocalNumber/Boolean`, `SetLocalNumber/Boolean` | local read / write | object, index (, value) |
| `ActionStartConversation`, `BeginConversation` | start dialogue | resref |

Each call site gets an `ArgStatus`: `constant` (every relevant argument is one constant), `constant-set` (every argument known, at least one a set), `partial` (some alternatives known), `dynamic` (some argument has no constant value). **Coverage** is reported two ways: over *all* relevant arguments and over the *key* arguments (those that decide what the call refers to: tag and entry, global name, module, script, template; not the value written). Dynamic sites are counted per routine kind and per reason.

Correctness check (local, not in CI): the static constants of the k1-patched profile's scripts were compared with the arguments observed when the VM (`cotoroid-ncs`) ran the same scripts against a recording host: 13,202 scripts, 22,420 observed calls, 0 mismatches (the probe was temporary and is not in the tree).

## 9. What static analysis cannot see

Journal and plot gaps that only play or original saves can settle, and the choice of start roots, are open.

* **Non-constant arguments.** A global, tag, module, script or template name that is computed (concatenation, `GetTag`, `GetGlobalString`), read from a variable the analysis cannot resolve, or passed by a caller whose argument is itself dynamic gives no edge. Dynamic travel (a `StartNewModule` whose module comes from a global string) is the main reason `--from` reaches fewer modules than the default start.
* **Scripts run by computed name.** `ExecuteScript(name, ...)` with a dynamic name, and every script the engine runs by convention (a module's name-derived scripts, the party-member and area-transition hooks it calls by rule), are not edges. A script in a module's resources that nothing names is unattached.
* **Conditions.** Condition scripts, `LinkedToFlags`, door locks and `Active` links are annotations. A transition or a link that is never satisfiable in play is still traversable; a quest whose only setter is behind an impossible condition is reported reachable.
* **State.** Globals have no values in the reachability: a script that sets a global to 3 and a script that runs only when it is 3 are not connected by anything but the data edges. Locals are recorded and not followed. Loops reset the abstract state, so a value changed in a loop is not tracked across the back edge.
* **Engine-originated events.** Hooks the engine fires without a script slot naming them (area enter by the party creation, level-up, death) exist only where an event slot names a script.
* **Objects by tag.** The object argument of a local get/set is tracked when it comes from a constant tag (`GetObjectByTag`); the object that a tag stands for at run time is not resolved.
* **Saves.** A game loaded from a save resumes in any module; the default start (every root) is the closest static model of that, and does not read any save.
* **Modules outside the install.** A transition to a module the install lacks is kept as a node that is not *present* and is reported by `plot.transitions.target_exists`.

## 10. Output

`content plot [--profile P] [--json FILE] [--from MODULE]` prints the summary: nodes and edges per kind, the start and the roots, modules reachable / total, quest categories and end entries reachable / total with the categories not reached grouped by reason, globals read without a writer and written without a reader, transitions (total, dangling, missing entry waypoint), and the constant-argument coverage (all and key arguments, dynamic sites per kind and reason). `content plot why <tag> <id>` prints the evidence chain of one entry, or "not reached" with its reason and its setters. `content check --all` runs the graph (disable with `--no-plot`, choose the start with `--plot-from`).

`--json FILE` writes one JSON object: profile, fingerprint, start, `nodes` (id, kind, reached, attributes), `edges` (`[from, to, kind, label]` by node index), `journal` (tag, entries with id, end, reached, setters, reason), `modules` and `summary`. It contains resrefs, tags, global names, journal ids and numbers; no dialogue or other game text. The file is refused unless its path is under the private root; the usual place is its logs folder. Two exports of one profile are byte-identical.

## 11. Reuse

The playtest bot (PLAN §6, Phase 3) reuses this graph: it reads `PlotGraph` and `Analysis` (`chain`, `adjacency`), not the CLI. The graph is a fixed point of the content, so a bot route can be checked against it (a step the graph cannot explain is either a dynamic edge or a bug).
