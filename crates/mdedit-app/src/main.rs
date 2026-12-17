mod app;
mod assets;
mod attachments;
mod board_pictures;
mod dialogs;
mod doc;
mod palette;
mod properties;
mod quick_open;
mod search_panel;
mod welcome;
mod workspace;

use gpui_kit::component::input;
use gpui_kit::*;

actions!(
    mdedit,
    [
        Quit,
        OpenFolder,
        CloseVault,
        SwitchVault,
        NewWindow,
        OpenFolderInNewWindow,
        Save,
        NewNote,
        NewBoard,
        NewFolder,
        CloseTab,
        CloseOtherTabs,
        CloseTabsToRight,
        CloseTabsToLeft,
        NextTab,
        PreviousTab,
        ShowEditor,
        ShowSplit,
        ShowPreview,
        CycleView,
        QuickOpenFile,
        CommandPalette,
        SearchVault,
        ShowFiles,
        ShowLinks,
        ShowTags,
    ]
);

fn main() {
    // `mdedit [folder]` opens the folder as a vault straight away.
    let initial_vault = std::env::args_os().nth(1).map(std::path::PathBuf::from);

    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);

            cx.bind_keys([
                KeyBinding::new("cmd-q", Quit, None),
                KeyBinding::new("cmd-shift-o", OpenFolder, None),
                KeyBinding::new("cmd-alt-o", SwitchVault, None),
                KeyBinding::new("cmd-alt-n", NewWindow, None),
                KeyBinding::new("cmd-shift-w", CloseVault, None),
                KeyBinding::new("cmd-s", Save, None),
                KeyBinding::new("cmd-n", NewNote, None),
                KeyBinding::new("cmd-shift-n", NewFolder, None),
                KeyBinding::new("cmd-w", CloseTab, None),
                // as VS Code and Safari: ⌥⌘T closes the other tabs
                KeyBinding::new("cmd-alt-t", CloseOtherTabs, None),
                // gpui reports shift with punctuation as the shifted character
                // (⌘⇧] arrives as `cmd-}` on a US layout): bind both spellings
                KeyBinding::new("cmd-shift-]", NextTab, None),
                KeyBinding::new("cmd-}", NextTab, None),
                KeyBinding::new("cmd-shift-[", PreviousTab, None),
                KeyBinding::new("cmd-{", PreviousTab, None),
                KeyBinding::new("cmd-e", CycleView, None),
                KeyBinding::new("cmd-o", QuickOpenFile, None),
                KeyBinding::new("cmd-p", CommandPalette, None),
                KeyBinding::new("cmd-shift-p", CommandPalette, None),
                KeyBinding::new("cmd-shift-f", SearchVault, None),
                KeyBinding::new("cmd-1", ShowEditor, None),
                KeyBinding::new("cmd-2", ShowSplit, None),
                KeyBinding::new("cmd-3", ShowPreview, None),
            ]);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.set_menus(vec![
                Menu::new("mdedit").items([MenuItem::action("Quit mdedit", Quit)]),
                Menu::new("File").items([
                    MenuItem::action("New Note", NewNote),
                    MenuItem::action("New Board", NewBoard),
                    MenuItem::action("New Folder", NewFolder),
                    MenuItem::action("Save", Save),
                    MenuItem::separator(),
                    MenuItem::action("New Window", NewWindow),
                    MenuItem::action("Switch Vault…", SwitchVault),
                    MenuItem::action("Open Folder…", OpenFolder),
                    MenuItem::action("Open Folder in New Window…", OpenFolderInNewWindow),
                    MenuItem::action("Close Tab", CloseTab),
                    MenuItem::action("Close Other Tabs", CloseOtherTabs),
                    MenuItem::action("Close Tabs to the Right", CloseTabsToRight),
                    MenuItem::action("Close Tabs to the Left", CloseTabsToLeft),
                    MenuItem::action("Close Vault", CloseVault),
                ]),
                // the editor's own actions: a note's text field takes them
                Menu::new("Edit").items([
                    MenuItem::action("Undo", input::Undo),
                    MenuItem::action("Redo", input::Redo),
                    MenuItem::separator(),
                    MenuItem::action("Cut", input::Cut),
                    MenuItem::action("Copy", input::Copy),
                    MenuItem::action("Paste", input::Paste),
                    MenuItem::separator(),
                    MenuItem::action("Select All", input::SelectAll),
                ]),
                Menu::new("Go").items([
                    MenuItem::action("Open File…", QuickOpenFile),
                    MenuItem::action("Command Palette…", CommandPalette),
                    MenuItem::action("Search in Vault", SearchVault),
                    MenuItem::separator(),
                    MenuItem::action("Next Tab", NextTab),
                    MenuItem::action("Previous Tab", PreviousTab),
                ]),
                Menu::new("View").items([
                    MenuItem::action("Files", ShowFiles),
                    MenuItem::action("Search", SearchVault),
                    MenuItem::action("Links and Backlinks", ShowLinks),
                    MenuItem::action("Tags", ShowTags),
                    MenuItem::separator(),
                    MenuItem::action("Editor Only", ShowEditor),
                    MenuItem::action("Editor and Preview", ShowSplit),
                    MenuItem::action("Preview Only", ShowPreview),
                    MenuItem::separator(),
                    MenuItem::action("Cycle Layout", CycleView),
                ]),
            ]);
            cx.on_window_closed(|cx, _| {
                app::forget_closed_windows(cx);
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            app::open_window(initial_vault, cx);
            cx.activate(true);
        });
}
