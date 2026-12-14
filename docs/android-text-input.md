# Can `TextField` stop being an `EditText` on Android?

Decision record for [#177](https://github.com/Nilk-Framework/nilk/issues/177),
part of [#183](https://github.com/Nilk-Framework/nilk/issues/183). It follows
[android-rendering.md](android-rendering.md), which leaves `TextField` as an
`EditText` until this spike decides.

**Status:** proposed.

## Decision

`TextField` stays an `EditText`. It is the one `android.widget` class that
#183 keeps, as an agreed exception.

A View that draws its own text and talks to the keyboard through its own
`InputConnection` handles the everyday cases as well as `EditText` does. The
prototype in `spikes/android-textfield/drawn-field.patch` shows this. What it
is missing is the long tail of text editing, listed under
[Gaps](#gaps-in-the-prototype). Each gap is small, but together they are
what `TextView` (16,000 lines in Android 14) and its `Editor` (8,000) have
gathered since Android 1.0. Users notice when one is missing: no selection
handles, no magnifier, no spell check, no undo.

`EditText` is not deprecated. It is the platform's text input control, and
it gets new IME features (stylus handwriting, handwriting gestures) from the
platform without any work from Nilk. "Maintenance mode" applies to the
`android.widget` toolkit as a way to build UIs. It does not mean `EditText`
input is going away. Compose's own `BasicTextField` reimplemented all of
this, and has needed years of releases to catch up.

The patch stays in the repo as a reference, in case the gaps become worth
closing later (see [What replacing it would take](#what-replacing-it-would-take)).

## The prototype

`drawn-field.patch` replaces the `EditText`-based `NilkField` in
`NilkWidgets.kt` with `NilkField.kt`, a plain `View` (about 850 lines):

- **Text and keyboard.** An `Editable` holds the text.
  `onCreateInputConnection` returns a `BaseInputConnection` over it, with
  batch edits, editor actions, extracted text and context menu actions.
  `EditorInfo` is filled in the way `TextView` fills it: input type, IME
  action, the navigate next/previous flags, no-enter-action for multi-line,
  initial selection and caps mode, hint, and surrounding text on API 30+.
- **Change tracking.** A `TextWatcher`/`SpanWatcher` on the text, like
  `TextView`'s `ChangeWatcher`. It keeps the IME's selection up to date and
  sends text-changed events to Rust, autofill and extracted-text monitors.
- **Hardware keys.** Delete and forward delete by grapheme, Enter, arrows
  (with Shift to select), Home/End, Ctrl+A/C/X/V, and typed characters.
- **Touch.** A tap focuses the field, places the cursor and shows the
  keyboard. A double tap or long press selects a word and opens the floating
  Cut/Copy/Paste/Select all toolbar (`ActionMode.TYPE_FLOATING`).
- **Drawing.** `BoringLayout`/`StaticLayout`, scrolled sideways when
  single-line and vertically when multi-line. It draws the hint, the
  selection, and a cursor that blinks every 500 ms using the theme's
  `textCursorDrawable`. Passwords use `PasswordTransformationMethod`, set up
  the way `TextView` sets it up, so the last typed character shows for a
  moment.
- **Theme.** Background, colors, hint color, highlight, minimum height and
  text appearance come from the theme's `editTextStyle`. They are read again
  when the theme changes (dark mode).
- **Autofill and accessibility.** `AUTOFILL_TYPE_TEXT` with value and
  structure. Accessibility reports the field as an `EditText`, editable,
  password and multi-line, with input type, selection, and the set text,
  set selection and paste actions.

Size: on the login example, the APK grows by 16 KB and `classes.dex` by
11.6 KB (deflated), with R8.

To try it, apply the patch from the repository root and build an example
with a text field:

```sh
git apply spikes/android-textfield/drawn-field.patch
cargo nilk build android --release --app examples/login
```

## What was tested

Tested on a Redmi 13C (Android 14, MIUI) with Gboard, the only keyboard
installed. Each test ran on a build of `main` (`EditText`) and on a build
with the patch, using the `login` and `notes` examples.

| Test | Result |
| --- | --- |
| Field bounds (login email and password, notes title and body) | Identical |
| Typing on Gboard's keys, an email address | Identical text |
| Fast typing, a 52-character burst plus key events | No lost input in either |
| Glide typing, and Gboard's whole-word delete | Identical |
| Backspace | Identical |
| IME action Next: focus moves on, keyboard stays up | Identical |
| Submit from the keyboard | Identical (signed in) |
| `EditorInfo` (input type, IME options) for email and password | Identical |
| Password dots, last character shown briefly, Show/Hide toggle | Identical |
| Floating toolbar on long press, and paste | Identical items; paste works |
| Autofill: Password Manager offers to save after sign-in | Identical |
| Accessibility node (class, text or hint, password, editable) | Identical |
| Light mode: pixels of typed text, cursor masked | Identical (0 px differ) |
| Cursor blink | Same rate (500 ms) |
| Multi-line notes body: Enter, then scrolling | Identical (0 px differ) |
| Hardware arrows then typing | Identical text |
| Ctrl+A then Delete | Both empty the field |
| Autocorrect ("teh") | Neither corrected (Gboard setting) |

Not tested: other keyboards (SwiftKey, Samsung), the full-screen extract
editor in landscape, TalkBack used by hand, physical keyboards beyond `adb`
key events, and devices other than this one.

## Gaps in the prototype

Each of these is something `EditText` does that the prototype doesn't, or
does differently:

- **Selection handles, insertion handle and magnifier.** Nothing to drag to
  change a selection or move the cursor.
- **Word selection.** It uses ICU's word iterator, so a long press on
  `hello@example.com` selects `@`. `EditText` selects `hello`, using its own
  `WordIterator` rules.
- **Smart selection** (addresses, phone numbers) and text classifier actions
  in the toolbar.
- **Spell check** (underlines and suggestions from the spell checker
  service) and the suggestion popup.
- **Undo and redo** (Ctrl+Z, and the toolbar on some devices).
- **Drag and drop** of text in and out.
- **Stylus handwriting** (API 33+) and **handwriting gestures** (API 34+),
  which need `TextView`'s editor.
- **`requestCursorUpdates` / `CursorAnchorInfo`**, used by IMEs for
  floating candidate windows and by some CJK and handwriting keyboards.
- **`commitContent`** (images and GIFs from the keyboard). `EditText` only
  takes these if the app opts in, but the hook would be gone.
- **Digit and phone key filtering** for hardware keys (`DigitsKeyListener`).
  Soft keyboards get the right layout from the input type either way.
- **Full-screen extract mode** in landscape is untested.

## What replacing it would take

Closing the gaps above, roughly in the order users would notice them:

1. Selection and insertion handles with the magnifier (`Magnifier`, API 28+).
2. Word boundaries that match `TextView` for long press and double tap.
3. Undo/redo.
4. Spell check through `SpellCheckerSession`.
5. `requestCursorUpdates` and `CursorAnchorInfo`.
6. Stylus handwriting (`View.setAutoHandwritingEnabled` works on any View
   with an `InputConnection` on API 33+, but needs testing) and handwriting
   gestures.
7. Testing with at least SwiftKey, Samsung Keyboard and a CJK keyboard, and
   with TalkBack.

That is a few weeks of work, and then ongoing upkeep as Android adds new
input features. For now, that cost buys only the removal of one class that
isn't going away.
