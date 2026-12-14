# Notices

Third-party code reused in this project is listed here with its source and license.

## Crates under other licenses

Most of the app's dependencies are ordinary Cargo dependencies and are not listed here. These were added with a feature, and their license texts ship in the macOS app as `THIRD-PARTY-LICENSES.txt` (written by `packaging/macos/build-dmg.sh` from the crates Cargo downloads):

| Crate | Used for | License | Source |
| --- | --- | --- | --- |
| `egui_code_editor` 0.5.1, by Roman Chumak | The formula editor's text area: line numbers, coloring, autocomplete (M10a) | MIT | <https://github.com/p4ymak/egui_code_editor> |
| `opener` 0.8 (a dependency of `egui_code_editor`) | Opening links; the formula editor turns links off | MIT or Apache-2.0 | <https://github.com/Seeker14491/opener> |

Both licenses are compatible with GPL-3.0-or-later.
