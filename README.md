# DiskWren

Instant file search, disk space recovery and folder tidy-up for Windows, in one small program. Like its namesake bird, it is small and quick.

Written from scratch in Rust, guided by a study of voidtools Everything. It contains no Everything code and is not affiliated with voidtools.

**Files are moved only from "Free up space" and "Tidy up", after you confirm.** Search, sizes and the report only read. The program writes its own settings and the log of operations in `%APPDATA%\DiskWren`.

![Search results sorted by size](docs/search.png)

<details>
<summary>More screenshots</summary>

**Group sizes**
![Space taken by each group](docs/groups.png)

**Free up space**
![Files that can be removed, split by user and kind](docs/free-up-space.png)

**Tidy up**
![Before and after preview of the Downloads folder](docs/tidy-up.png)

</details>

The screenshots show the real interface on a demo drive with made-up files.

## What it does

- **Search** every file and folder by name, path, type, size or date, with results as you type.
- **Automatic refresh**: the list follows new, renamed, moved and deleted files.
- **Group sizes**: how much space games, apps, projects, media, AI models and your own groups take.
- **Free up space**: temporary files, caches, identical duplicates, interrupted downloads, used installers and extracted archives.
- **Tidy up**: sorts Desktop, Downloads, Documents, Pictures and Videos, with a before/after preview.
- **Undo** for both, as long as the files are still in the Recycle Bin or where they were moved.

## Requirements

- 64-bit Windows 10 or 11.
- Administrator rights are optional. With them, NTFS drives are read directly from their file table, which is much faster, protected folders are included and the list refreshes by itself.
- Fixed and removable drives with any file system Windows can read. Drives that are not NTFS use the normal, slower scan. Network drives are not listed.
- No internet connection: the program contains no network code.

## Installation

Download `DiskWren.exe` from the [latest release](https://github.com/anto-scar/diskwren/releases/latest). There is nothing to install.

The program is not signed, so Windows SmartScreen may warn you the first time: choose **More info**, then **Run anyway**, only if you downloaded it from this page.

To check the download, compare the result of `Get-FileHash DiskWren.exe` in PowerShell with the SHA-256 in the release notes.

To remove DiskWren, press **Remove** in the **Drives** tab if you set up the administrator start, then delete `DiskWren.exe` and the folder `%APPDATA%\DiskWren`. That folder holds the log needed to undo past operations.

## Getting started

1. Open `DiskWren.exe`, choose the drives and press **Start scan**.
2. Type in **Search**, or open **Group sizes**, **Free up space** or **Tidy up**.
3. To always open it as administrator (fast reading, protected folders included): **Drives** tab, **Set up**. You confirm once. A protected copy goes to `C:\Program Files\DiskWren`, a DiskWren entry appears in the Start menu, and the program always opens as administrator without asking.
4. After an update, open the new `DiskWren.exe`: Windows asks once more, then the protected copy is up to date. **Remove**, in the same place, takes everything away.

| Action | Effect |
|---|---|
| Double-click a folder | Opens it in File Explorer |
| Double-click a file | Shows it selected in its folder |
| Enter | Opens the file or folder |
| Right-click | Open, show, copy path, add to "Free up space", put in a group, never suggest (folders) |
| Arrows, Page Up, Page Down | Move the selection |
| Ctrl+F | Goes to the search box |
| Ctrl+Shift+C | Copies the path |
| F5 | Reads the drives again |

## Search

| Type | Finds |
|---|---|
| `sea photo` | names with both words |
| `photo \| video` | names with either one |
| `photo !old` | leaves out a word |
| `"sea photo"` | exact text |
| `*.pdf`, `img_??` | wildcards, on the whole name |
| `ext:pdf;docx` | file types |
| `size:>1gb`, `size:<=500kb`, `size:10mb..50mb` | size |
| `dm:7`, `dm:>365` | changed in the last 7 days, or over a year ago |
| `file:`, `folder:` | only files or only folders (`cartella:` still works) |
| `downloads\photo` | also searches in the path |

## Automatic refresh

As administrator, on NTFS drives, new, renamed, moved and deleted files appear within a few seconds. The bottom bar says "updates by itself".

- The list stays where you are and the selected file stays selected.
- Proposals already open in "Free up space" and "Tidy up" don't change. As always, every file is checked again before it is moved.
- It reads the change journal that Windows already keeps. DiskWren never creates or changes it.

## Sorting

- **Search:** "Sort by" name, path, type, size, size on disk, date modified or created. "Then by" decides ties. "Folders first" keeps them on top.
- **Group sizes:** by name, size, program, data, cache or number of files. Applies to the groups and to what they contain.
- The button next to it reverses the order. You can also click the column titles.
- Your choice is remembered.

## Group sizes

- Every file counts once. Priority: your groups, games, AI models, apps and system, projects, file type.
- Games: lists from Steam, Epic, GOG and Ubisoft, plus the usual folders (Xbox, Riot, Minecraft...).
- Apps: the list of installed programs, the Store, and folders in AppData matched by name.
- `?` marks a name taken only from the folder. If it is wrong, use **Put in a group**.
- Sizes are the space really used on disk. With normal reading they are estimated upwards.

## Free up space

1. Choose the drive and how much to free, then **Find what to free up**.
2. The list is split by user and by kind. Only your safe files are already selected, up to the goal.
3. **Continue** opens the confirmation, with a section for each user. For someone else's files you must state that you asked them; **Copy list** prepares the text to send.
4. Files go to the Recycle Bin. **Undo everything** puts them back, **Free the space now** permanently deletes only those. Past operations stay under "Previous operations".

The confirmation also has **Delete right away, without the Recycle Bin**. It is off by default and can't be undone.

| What it looks for | When |
|---|---|
| Temporary files | In `AppData\Local\Temp`, unused for 7 days, contents included |
| Cache | Known caches only: Chromium browsers and programs, Firefox, shaders. Development ones (npm, Gradle...) in yellow |
| Identical duplicates | Same content, checked again byte by byte before deleting. One copy always stays |
| Interrupted downloads | `.crdownload`, `.part` and similar, unused for 7 days |
| Installers already used | Loose `.exe` and `.msi` files in Downloads, unused for 30 days, of a program that is already installed (matched by name). Never selected automatically |
| Archives already extracted | `.zip`, `.7z` and `.rar` in Downloads or on the Desktop, unused for 14 days, next to a folder with the same files. Before deleting, every file is read again and compared (CRC32). Never selected automatically |
| Chosen by you | Right-click in search or in the groups |

**Protections in the code** (`vietato` in `src/libera.rs`): Windows, programs, program data, a `Claude` folder at the top of a drive, OneDrive, game saves, projects, virtual disks, files that may hold passwords, keys or recovery codes, folders you protected.

**Before every operation** the program moves two test files of its own to the Recycle Bin and restores them. If that fails, it stops and touches nothing.

## Tidy up

1. Choose the folder (Desktop, Downloads, Documents, Pictures or Videos) and the criterion: recommended, topic, type, date, size, use, or two combined.
2. The preview shows every item before and after, with the reason. Untick what you don't want to move.
3. **Apply** asks for confirmation. **Undo everything** puts it all back, even days later, from "Previous tidy-ups".

- Staying where they are: shortcuts, projects, protected files and anything that arrived or changed in the last 14 days.
- Under "To decide": programs, unknown types, files whose name already exists at the destination, files that would need a new folder for fewer than 3 items.
- In Documents, Pictures and Videos only loose files are tidied: your folders are not touched. Photos and videos already in Pictures and Videos are sorted inside them.
- In Downloads, installers and archives that seem already extracted go under "To decide", because you may want to delete them. Incomplete downloads stay: Free up space takes care of them.
- For photos, screenshots and recordings the date written in the name counts, if there is one.
- Folders move whole and are never selected automatically.
- New folders have English names (`Invoices`, `School`, `Photos`...). Italian ones you already have (`Fatture`, `Scuola`, `Foto`...) are recognised and used. Topics are recognised mostly from Italian words in file names.
- No file is deleted, renamed or overwritten.

## Settings and data

There is no settings page: DiskWren remembers what you choose. Everything is in `%APPDATA%\DiskWren`.

| File | Contents |
|---|---|
| `impostazioni.json` | chosen drives, your groups, protected folders, sorting |
| `registro\*.json` | log of each operation, used by "Undo everything" |
| `ultimo-avvio.txt`, `admin-setup.txt` | last start and result of the administrator setup |

To protect a folder, right-click it and choose **Never suggest**. The list of protected folders, with **Remove protection**, is in **Free up space**.

## Command line

| Command | Effect |
|---|---|
| `DiskWren.exe` | opens the window |
| `DiskWren.exe --report` | writes `report.txt` next to the program, with the group sizes and without the list of files |
| `DiskWren.exe --avvia` | opens the window and starts scanning the drives chosen last time |
| `DiskWren.exe --configura-admin` | same as **Set up** in the Drives tab |
| `DiskWren.exe --rimuovi-admin` | same as **Remove** in the Drives tab |
| `DiskWren.exe --live-test` | checks the automatic refresh on files of its own, compares the index with a full read and writes `live-test.txt` next to the program. Needs administrator rights |

If the administrator start is set up, opening the window goes through the protected copy, which ignores `--avvia`.

## Troubleshooting

| Problem | What to do |
|---|---|
| SmartScreen blocks the program | It is not signed. Check the SHA-256, then **More info**, **Run anyway** |
| The scan is slow, or folders are missing | Use **Restart as administrator** in the Drives tab. Only NTFS drives get the fast reading |
| The bottom bar says "press F5 to refresh" | At least one drive is not NTFS, or DiskWren is not running as administrator |
| "The copy that runs as administrator is a different version" | Press **Update the copy** in the Drives tab |
| "The Recycle Bin on ... holds up to ..." | The bin is too small for the selection. Empty it, or choose fewer files |
| Some files were skipped | They changed after the scan, are in use, or Windows refused. The reason is next to each one, and they stay where they are |
| A name in Group sizes is wrong | It was guessed from the folder. Right-click, **Put in a group** |
| `report.txt` is not written | Move `DiskWren.exe` to a folder you can write to |

## Limits

- The list updates by itself only on NTFS drives, when DiskWren runs as administrator. Otherwise press F5.
- A file that keeps growing while a program holds it open, such as a log, may show its old size until it is closed. The modified date of a folder can lag behind too.
- Search looks at names and paths, not inside files.
- Archives split in parts, with an encrypted file list, or in formats such as `.tar.gz` are never suggested as already extracted.
- Topics in "Tidy up" are recognised mostly from Italian words.
- It has been used on one PC so far. "Tidy up" is covered by automated tests but has had little real use. Check the lists before confirming, and keep a backup of anything important.

## Building

You need Windows, a recent stable [Rust](https://rustup.rs) and the Visual Studio C++ build tools, which the Rust installer offers to add.

```
git clone https://github.com/anto-scar/diskwren.git
cd diskwren
cargo build --release
```

The program is `target\release\diskwren.exe`. Comments and internal names are in Italian.

Run the tests with `cargo prova`. Plain `cargo test` on Windows skips the ones that move files. They use a fake drive and a fake Recycle Bin in the temporary folder, never your files. Don't distribute a build made with `--features prova`.

Lint with `cargo clippy --all-targets -- -D warnings`, with and without `--features prova`. Tests and lint also run on GitHub for every pull request and push to `main`.

| File | Contents |
|---|---|
| `src/mft.rs` | direct reading of the NTFS file table (MFT) |
| `src/indice.rs` | in-memory index, normal scan, folder totals, updates |
| `src/vivo.rs` | follows the Windows change journal and keeps the index up to date |
| `src/ricerca.rs` | search syntax and engine |
| `src/gruppi.rs` | recognising groups and their sizes |
| `src/sistema.rs` | everything Windows: drives, registry, File Explorer, administrator start |
| `src/libera.rs` | what may be freed and what may not |
| `src/archivio.rs` | reads the file list of `.zip`, `.7z` and `.rar` archives |
| `src/riordino.rs` | where each item would go, and why |
| `src/cestino.rs` | the only module that moves or deletes files; log and undo |
| `src/rapporto.rs` | text report |
| `src/finestra.rs`, `src/vista_*.rs`, `src/tabella.rs` | interface |
| `tests/`, `examples/` | tests and read-only tools |

## Credits

- Made by [anto-scar](https://github.com/anto-scar).
- The idea of an instant search based on the NTFS file table comes from [Everything](https://www.voidtools.com) by voidtools.
- Built with [egui and eframe](https://github.com/emilk/egui), [rayon](https://github.com/rayon-rs/rayon), [blake3](https://github.com/BLAKE3-team/BLAKE3), [memchr](https://github.com/BurntSushi/memchr), [serde_json](https://github.com/serde-rs/json), [sevenz-rust2](https://crates.io/crates/sevenz-rust2), [winreg](https://crates.io/crates/winreg), [windows-sys](https://github.com/microsoft/windows-rs) and [winresource](https://crates.io/crates/winresource).

## License

[MIT](LICENSE). The licenses of the libraries inside the program are in `THIRD-PARTY-LICENSES.txt`, next to each release.
