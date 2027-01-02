# Settings from the manifest

The launcher builds a game's Settings screens from the `config` and `settings` parts of the
`recomplauncher.json` in its release. The format is [RecompLauncher's](https://github.com/elripalda/RecompLauncher/blob/main/docs/DEVELOPERS.md#settings-in-the-launcher),
so one manifest serves both launchers. Fields the launcher doesn't know are ignored.

## Supported

| Manifest | Control |
| --- | --- |
| `choices` with labels Off/On (or No/Yes, Disabled/Enabled, False/True) | toggle |
| `choices`, at most 3, short labels | segmented buttons |
| `choices`, otherwise | dropdown |
| `slider` (`format`: `%g`, `%d`, `%.Nf`) | slider |
| `bindings` (`separator`, `max`, `names`, `pad`) | key chips |
| `text` (launcher extension) | text field |

Also: `group` (heading), `advanced` and `groups[].advanced` ("Show advanced options", remembered
per game), `when` (greyed out unless the keys match), `in: "args"` (the pick is remembered in
`<data>/launcher-settings.json` and added to the command line by `launch_args`), `defaults`.
Config files: `toml` (edited in place, comments and unknown keys kept) and `json`; `file` may be
a path or a list of `{path, if}`. Placeholders: `{install}`, `{data}`, `{home}`, `{documents}`,
`{local}`, `{config}`. `ini` is rejected with a message for now.

## Launcher extensions (ignored by RecompLauncher)

- `tab`: sub-tab of the setting, one of `Display`, `Graphics`, `Audio`, `Controls`, `Saves`,
  `Game` (default `Game`). `group` is the heading inside the tab. The launcher adds one tab of its own that manifests don't fill, `About`, and a **Files** section at the top of `Game` (each file the game was prepared from, with a "Change" button that picks another file for that input only: the choice is kept and the game then offers a rebuild, nothing is built on its own, and choosing the file already in use changes nothing; shown even before the game is prepared, and not at all for a game whose manifest asks for none).
- `prepare.cancel_args` and `prepare.check_args`: how to stop the preparation cleanly and how to
  ask whether a build is still current (`docs/library.md`).
- `control`: `"toggle"` (exactly two choices), `"segmented"` or `"dropdown"`, to override the
  automatic choice above.
- `text`: `{ "key": "player/name" }`, a free-text value of at most 256 characters.
- `saves` (top level, the same list the library keeps when a build is deleted): the **Saves** tab
  shows, above the manifest's own `Saves` settings, one section per listed folder with its files
  (size, date, an Open button for the folder, a two-click Delete per file) and two actions:
  **Back up** writes every file to one `.tar.gz` (each folder under `save<i>/`), **Restore** puts a
  backup's files back, replacing files of the same name and leaving the others. A backup with a
  path outside the listed folders, a link or anything but files is refused whole, before anything is
  written. The code is `src/settings/saves.rs`.

## Validation

A manifest with duplicate ids, several control kinds in one setting, an undeclared config, an
unknown tab, a slider with `min >= max`, an unsupported number format, and so on is rejected as
a whole with a message shown in place of the settings. A rejected change (value out of range,
unknown key name, too many keys, a setting whose `when` doesn't hold) is not written and shows
its message above the settings.

## Wiring

The engine is `src/settings`: it loads a manifest and its values, applies a change and builds the
arguments of the `args` settings, all for an install and data folder. The library (`docs/library.md`) supplies that location
for the selected game and platform (`instance_location`), and adds the `args` settings to the
command line when it starts the game.
