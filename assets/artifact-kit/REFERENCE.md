# Artifact kit v1

The kit is injected before page scripts. Use ordinary HTML, CSS and JavaScript. No imports required. A fragment gets a UTF-8 document and one `<main data-drostje-artifact>`. For full control start with `<!doctype html>` and include that main. Use responsive natural flow. The dock scrolls above 45% of the window height. Avoid viewport-height shells and nested scrolling.

## Ways to reply with show_artifact

Use plain text for a shortcut like “Press Cmd-Escape.” Use a page for a keyboard reference.

```json
{"title":"Keyboard reference","html":"<table><thead><tr><th>Shortcut</th><th>Action</th></tr></thead><tbody><tr><td><kbd>Cmd-Escape</kbd></td><td>Focus the page header</td></tr><tr><td><kbd>Tab</kbd> / <kbd>Shift-Tab</kbd></td><td>Move between controls</td></tr></tbody></table>"}
```

Live verification report. Keep the returned id and send only changed data as work advances.

```json
{"title":"Verification","html":"<output data-drostje-text=stage>Checking the workspace</output>"}
```

Let the user try a change before deciding. This preview stays local until they send the form.

```json
{"title":"Type size","placement":"composer","html":"<form data-drostje=choose><p id=sample style=font-size:16px>The quick brown fox</p><label>Size <input name=px type=range min=12 max=32 value=16 oninput=\"document.getElementById('sample').style.fontSize=this.value+'px'\"></label><button>Use this size</button></form>"}
```

Ask for input and reserve space for feedback

```json
{"placement":"composer","title":"Scope","html":"<form class=ask data-drostje=answer><label>Which files? <input name=files required></label><button class=primary>Send</button><output data-drostje-text=note></output></form>"}
```

- `form[data-drostje]` submits named controls on submit or Cmd/Ctrl-Return. Attribute value gives the event type (default `submit`). Text is a string, repeated names and checkbox groups are arrays, a lone valueless checkbox is boolean, radios give a value or null. Disabled controls, passwords and files are skipped. With multiple actions Cmd/Ctrl-Return focuses a submit button for you to choose. A named submit button contributes its value. Edits stay on the page.
- A standalone `<button data-drostje-send=pick value=a>Alpha</button>` sends `{"value":"a","label":"Alpha"}`. Add `data-drostje-once` to a parent to lock the group on delivery. Use `<span data-drostje-status></span>` to place feedback.
- Custom interactions can send any JSON with `await drostje.send(type,data)`. Send on deliberate user actions. Keep transient edits, previews and filtering local. Event types match `[a-z][a-z0-9_.-]{0,63}`. The event must fit 32 KiB.
- Each event arrives as `{artifact,title,event:{v:1,id,type,data}}`. The promise resolves with `{status,reason}`. Window event `drostje:receipt` carries `detail:{id,status,reason}`. `queued` is intermediate. `delivered`, `failed` and `unknown` are final. Never automatically resend. Delivery only confirms transport.

## Live responses

Call `show_artifact` again with only `{"id":"<browser UUID>","data":{"note":"Include generated files?"}}`. Matching `data-drostje-text` elements get plain text. The page keeps its inputs and focus. Every update also fires `drostje:update` on window with the entire JSON object as `event.detail`. Use a listener for arbitrary rendering, for example `addEventListener('drostje:update', e => draw(e.detail.points))`. Updates apply to the live document and disappear on reload.

## Presentation

Defaults live in a low-priority CSS layer. Follow the live theme with `var(--dk-bg)` and the same prefix for fg, strong, muted, line, surface, tint, accent, ok, warn, bad, info, sans, serif, mono and size. Kit classes are optional.

- Layout includes `.row`, `.spacer`, `.grid`, `.card`, `.done`. Use `.ask` on forms, `.primary` on the main button.
- `.choices` wraps checkbox or radio labels. It, `[role=listbox]` and `[data-drostje-list]` support j/k, arrows, gg/G and Space/Return.
- `.meta`, `.pill`, `.tag`, `.status`, `.muted`, `.mono`, `.callout`, `.verdict`, `.ok .warn .bad .info .accent` style details and emphasis. Use `<progress>` for completion.
