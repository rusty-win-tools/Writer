using System.Text;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly ListView documents = List("Documents");
    private readonly ListView parts = List("Reading order");
    private readonly ListView fragments = List("Fragments");
    private readonly ListView editions = List("Editions");
    private readonly ListView variants = List("Fragment versions in this edition");
    private readonly ComboBox libraryPart = Picker("Fragment to append or replace");
    private readonly ComboBox insert = Picker("Fragment to reference");
    private readonly ComboBox audience = Picker("Edition to edit");
    private readonly ComboBox proofDoc = Picker("Document to publish");
    private readonly ComboBox proofEdition = Picker("Edition to publish");
    private readonly ComboBox format = Picker("Output format");
    private readonly TextBox filter = new() { PlaceholderText = "Find by name or key" };
    private readonly TextBox title = new() { MaxLength = 80, PlaceholderText = "Fragment name", FontSize = 18 };
    private readonly TextBox body = Editor("Write Markdown or insert a reference…");
    private readonly TextBox proof = Editor("");
    private readonly StackPanel reading = new() { Spacing = 12, MaxWidth = 800 };
    private readonly ScrollViewer readingView = new() { Visibility = Visibility.Collapsed };
    private readonly TextBlock docTitle = Heading("Opening library…");
    private readonly TextBlock orderInfo = Hint("");
    private readonly TextBlock fragmentInfo = Hint("");
    private readonly TextBlock saveState = Caption("");
    private readonly TextBlock editionInfo = Hint("");
    private readonly TextBlock stats = Hint("");
    private readonly TextBlock proofInfo = Hint("");
    private readonly Border partsEmpty = new();
    private readonly TextBlock fragmentMatches = Hint("");
    private readonly Border fragmentForm = new() { Visibility = Visibility.Collapsed };
    private readonly Border fragmentEmpty = Prompt("\uE70F", "Write a reusable fragment",
        "Choose New fragment to start writing, or import Markdown files. Each fragment has a permanent key.");
    private readonly Border variantsEmpty = Prompt("\uE8F1", "No fragments yet",
        "Create a fragment first. Then choose a named edition to customize or omit it.");
    private readonly Border proofEmpty = RustyUi.Empty("\uE8A5", "Review the assembled document",
        "Choose a document and edition, then build a proof to check references. Use Markdown or HTML source to inspect the full output.");
    private readonly Panel variantTools = RustyUi.Toolbar();
    private readonly Button previousPage = new() { Content = "Previous" };
    private readonly Button nextPage = new() { Content = "Next" };
    private readonly Button copyProof = new() { Content = "Copy Markdown" };
    private readonly Button exportProof = new() { Content = "Export" };
    private readonly DispatcherTimer autosave = new() { Interval = TimeSpan.FromMilliseconds(600) };
    private readonly SemaphoreSlim writes = new(1, 1);
    private JsonElement state;
    private bool busy, binding, inherited, abbreviated;
    private int proofPage, proofPages;
    private long revision, saved;
    private string? doc, key;
    private string edition = "";
    private bool Dirty => revision != saved;
    private static string Display(string edition) => edition == "" ? "Shared" : edition;
    private static string Named(ComboBox picker) => picker.SelectedIndex > 0 ? picker.SelectedItem?.ToString() ?? "" : "";

    private static TextBox Editor(string placeholder) => new()
    {
        AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, FontFamily = new FontFamily("Consolas"),
        FontSize = 16, Padding = new Thickness(14), PlaceholderText = placeholder,
        VerticalAlignment = VerticalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Top
    };

    private static ListView List(string name)
    {
        var list = new ListView { IsItemClickEnabled = true, ItemContainerStyle = StyleFor("ResultItem") };
        AutomationProperties.SetName(list, name);
        return list;
    }

    private static ComboBox Picker(string label)
    {
        var combo = new ComboBox { PlaceholderText = label, MinWidth = 0, HorizontalAlignment = HorizontalAlignment.Stretch };
        AutomationProperties.SetName(combo, label);
        return combo;
    }

    private static TextBlock Hint(string text)
    {
        var hint = Caption(text);
        hint.TextWrapping = TextWrapping.Wrap;
        hint.TextTrimming = TextTrimming.None;
        return hint;
    }

    private static Border Prompt(string glyph, string label, string description)
    {
        var prompt = RustyUi.Empty(glyph, label, description);
        prompt.Style = StyleFor("Inset");
        return prompt;
    }

    private static Grid Layout(int fill, params FrameworkElement[] controls)
    {
        var grid = new Grid { RowSpacing = 10 };
        for (int i = 0; i < controls.Length; i++)
        {
            grid.RowDefinitions.Add(new RowDefinition { Height = i == fill ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });
            Grid.SetRow(controls[i], i);
            grid.Children.Add(controls[i]);
        }
        return grid;
    }

    private static ScrollViewer Split(FrameworkElement left, FrameworkElement right, double minimumHeight = 400)
    {
        const double breakpoint = 650;
        var library = Card(left);
        library.Padding = new Thickness(12);
        var workspace = Card(right);
        var page = new ScrollViewer { Content = RustyUi.Pair(library, workspace, breakpoint, .46) };
        page.SizeChanged += (_, e) =>
        {
            workspace.Height = Math.Max(minimumHeight, e.NewSize.Height);
            library.Height = e.NewSize.Width < breakpoint ? 232 : workspace.Height;
        };
        return page;
    }

    private static StackPanel FragmentLabel(string name, string id)
    {
        var label = RustyUi.Cell(name);
        label.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        return new StackPanel { Spacing = 3, Children = { label, RustyUi.Cell($"{{{{>{id}}}}}", muted: true) } };
    }

    private static Grid VersionRow(FrameworkElement fragment, string version, string? number = null, bool header = false)
    {
        var status = RustyUi.Cell(version, muted: header || version == "Shared");
        return number == null ? RustyUi.Cells((fragment, 3), (status, 1)) :
            RustyUi.Cells((RustyUi.Cell(number, numeric: true, muted: true), .5), (fragment, 3), (status, 1));
    }

    private static Border VersionHeader(bool numbered)
    {
        var header = RustyUi.Inset(VersionRow(Caption("Fragment"), "Version", numbered ? "#" : null, header: true));
        header.Padding = new Thickness(12, 7, 14, 7);
        return header;
    }

    private Button Command(string text, Func<Task> run, bool primary = false) =>
        ActionButton(text, () => WithSavedAsync(run), primary);

    private Button PartCommand(string label, Func<Task> run, Func<int, bool> available)
    {
        var button = new Button { Content = label, IsEnabled = false };
        void Update() => button.IsEnabled = available(parts.SelectedIndex);
        parts.SelectionChanged += (_, _) => Update();
        libraryPart.SelectionChanged += (_, _) => Update();
        button.Click += async (_, _) => await GuardAsync(() => WithSavedAsync(run));
        return button;
    }

    private void BuildPages()
    {
        ReceivePathsAsync = paths => busy
            ? throw new InvalidOperationException("Finish the current library operation before opening a selection.")
            : WithSavedAsync(() => ReviewFilesAsync(paths));
        EnableFileDrop();
        AutomationProperties.SetName(filter, "Find fragments");
        AutomationProperties.SetName(body, "Fragment Markdown");
        AutomationProperties.SetName(title, "Fragment name");
        AutomationProperties.SetName(proof, "Assembled output");
        ScrollViewer.SetVerticalScrollBarVisibility(body, ScrollBarVisibility.Auto);
        ScrollViewer.SetVerticalScrollBarVisibility(proof, ScrollBarVisibility.Auto);
        parts.Header = VersionHeader(numbered: true);
        var ordering = RustyUi.Toolbar(PartCommand("Edit part", OpenPartAsync, i => i >= 0),
            PartCommand("Up", () => PartAsync("move", -1), i => i > 0),
            PartCommand("Down", () => PartAsync("move", 1), i => i >= 0 && i + 1 < parts.Items.Count),
            PartCommand("Remove", () => PartAsync("detach"), i => i >= 0));
        var attach = RustyUi.Toolbar(
            PartCommand("Append", () => PartAsync("append"), _ => doc != null && libraryPart.SelectedItem != null),
            PartCommand("Replace", () => PartAsync("replace"), i => i >= 0 && libraryPart.SelectedItem != null));
        var order = Layout(2, Row(new FontIcon { Glyph = "\uE8A5", FontSize = 16 }, docTitle, Command("Proof", OpenProofAsync)),
            orderInfo, new Grid { Children = { parts, partsEmpty } }, ordering, RustyUi.Pair(libraryPart, attach, 418, 1.2));
        var docActions = new MenuFlyout();
        void DocAction(string label, Func<Task> action)
        {
            var item = new MenuFlyoutItem { Text = label };
            item.Click += async (_, _) => await GuardAsync(() => WithSavedAsync(action));
            docActions.Items.Add(item);
        }
        DocAction("Import Markdown…", ImportAsync);
        DocAction("Undo or redo library change…", HistoryAsync);
        DocAction("Library location and recovery…", RecoveryAsync);
        DocAction("Delete document…", DeleteDocumentAsync);
        var libraryHeading = RustyUi.Cells((Heading("Library"), 2.5), (RustyUi.Cell("Parts", numeric: true, muted: true), 1));
        libraryHeading.Padding = new Thickness(12, 0, 14, 0);
        AddPage("Documents", "\uE8A5", Split(Layout(1, libraryHeading, documents,
            new Button { Content = "Library actions", Flyout = docActions }), order), ActivateAsync,
            RustyUi.Toolbar(Command("Rename", () => NameAsync("document", true)), Command("Write part", () => NameAsync("fragment", append: true)),
                Command("New document", () => NameAsync("document"), true)));
        parts.DoubleTapped += async (_, _) => await GuardAsync(() => WithSavedAsync(OpenPartAsync));
        parts.KeyDown += async (_, e) =>
        {
            if (e.Key != VirtualKey.Enter) return;
            e.Handled = true;
            await GuardAsync(() => WithSavedAsync(OpenPartAsync));
        };
        documents.ItemClick += async (_, e) => await GuardAsync(() => WithSavedAsync(() =>
        {
            if (e.ClickedItem is not ListViewItem { Tag: string name }) return Task.CompletedTask;
            doc = name;
            ShowParts();
            return Task.CompletedTask;
        }));

        var tools = new MenuFlyout();
        void More(string text, Func<Task> action)
        {
            var item = new MenuFlyoutItem { Text = text };
            item.Click += async (_, _) => await GuardAsync(action);
            tools.Items.Add(item);
        }
        More("Undo typing", () => { if (!busy && !body.IsReadOnly) body.Undo(); return Task.CompletedTask; });
        More("Redo typing", () => { if (!busy && !body.IsReadOnly) body.Redo(); return Task.CompletedTask; });
        tools.Items.Add(new MenuFlyoutSeparator());
        More("Copy reference", () =>
        {
            if (key == null) throw new InvalidOperationException("Select a fragment first.");
            CopyText("{{>" + key + "}}");
            return Task.CompletedTask;
        });
        More("Append to current document", () => WithSavedAsync(async () =>
        {
            if (doc == null || key == null) throw new InvalidOperationException("Choose a document and a fragment.");
            await CallAsync(new { op = "append", doc, key });
            await RefreshAsync();
            Notify($"Appended {key} to {doc}.");
        }));
        More("Edit shared version", () => WithSavedAsync(() => LoadFragmentAsync(key, "")));
        More("Rename fragment…", () => WithSavedAsync(RenameFragmentAsync));
        tools.Items.Add(new MenuFlyoutSeparator());
        More("Save source copy", () => WithSavedAsync(() => CopyAsync("source"), false));
        More("Undo or redo library change…", () => WithSavedAsync(HistoryAsync));
        More("Show references", async () =>
        {
            var result = await CallAsync(new { op = "get", key, edition });
            var uses = result.GetProperty("uses");
            var lines = string.Join("\n", uses.EnumerateArray().Select(s => s.ToString()));
            await DialogAsync("Used by", new ScrollViewer { MaxHeight = 300, Content = new TextBlock
                { Text = lines == "" ? "No references yet." : lines, TextWrapping = TextWrapping.Wrap } }, "Done");
        });
        tools.Items.Add(new MenuFlyoutSeparator());
        More("Discard unsaved edits", () => WithSavedAsync(async () =>
        {
            if (Dirty && await ConfirmAsync("Discard unsaved edits?", "Return to the last saved version of this fragment.", "Discard"))
                await LoadFragmentAsync(key, edition);
        }, false));
        More("Delete unused fragment", () => WithSavedAsync(() => VariantAsync("deleteFragment")));
        saveState.Margin = new Thickness(0, 8, 0, 0);
        var metadata = new StackPanel { Spacing = 8, Children = { RustyUi.Pair(title, audience, 420, 1.6), fragmentInfo, variantTools } };
        fragmentForm.Child = Layout(1, metadata, body,
            Row(new FontIcon { Glyph = "\uE71B", FontSize = 15 }, insert, Command("Insert link", () => InsertAsync(false))),
            RustyUi.Toolbar(ActionButton("Save", FlushAsync, true), new Button { Content = "More", Flyout = tools }, saveState));
        AddPage("Fragments", "\uE8F1", Split(Layout(1, filter, fragments, fragmentMatches),
            new Grid { Children = { fragmentForm, fragmentEmpty } }, 430), ActivateAsync,
            RustyUi.Toolbar(Command("Import Markdown", ImportAsync), Command("New fragment", () => NameAsync("fragment"), true)));
        fragments.ItemClick += async (_, e) =>
        {
            if (e.ClickedItem is ListViewItem { Tag: string selected })
            {
                await GuardAsync(() => WithSavedAsync(() => LoadFragmentAsync(selected, edition)));
                if (key == selected) fragmentForm.StartBringIntoView();
            }
        };
        filter.TextChanging += (_, _) => ShowFragments();
        filter.KeyDown += (_, e) =>
        {
            if (e.Key == VirtualKey.Escape) { filter.Text = ""; e.Handled = true; }
        };
        audience.SelectionChanged += async (_, _) =>
        {
            if (binding) return;
            string value = Named(audience);
            await GuardAsync(() => WithSavedAsync(() => LoadFragmentAsync(key, value)));
        };
        body.BeforeTextChanging += (_, e) =>
        {
            if (binding) return;
            if (e.NewText.Contains('\0') || e.NewText.ReplaceLineEndings("\n").EnumerateRunes().Count() > 65_536)
            {
                e.Cancel = true;
                Notify("Use text up to 65,536 characters. This edit was not applied.", InfoBarSeverity.Warning);
            }
        };
        body.TextChanging += (_, _) => Changed();
        title.TextChanging += (_, _) => Changed();
        autosave.Tick += async (_, _) => { autosave.Stop(); await GuardAsync(FlushAsync); };

        variants.SelectionMode = ListViewSelectionMode.None;
        variants.Visibility = Visibility.Collapsed;
        variants.Header = VersionHeader(numbered: false);
        variants.ItemClick += async (_, e) =>
        {
            if (e.ClickedItem is ListViewItem { Tag: string selected })
                await GuardAsync(() => WithSavedAsync(() => EditAsync(selected, edition)));
        };
        var variantView = Layout(1, editionInfo, new Grid { Children = { variants, variantsEmpty } });
        AddPage("Editions", "\uE8B7", Split(Layout(1, Heading("Audiences"), editions), variantView), ActivateAsync,
            RustyUi.Toolbar(Command("Proof", OpenProofAsync), Command("Rename", () => NameAsync("edition", true)), Command("Remove", RemoveEditionAsync),
                Command("New edition", () => NameAsync("edition"), true)));
        editions.ItemClick += async (_, e) => await GuardAsync(() => WithSavedAsync(async () =>
        {
            string value = e.ClickedItem.ToString() ?? "";
            await LoadFragmentAsync(key, value == "Shared" ? "" : value);
            ShowVariants();
        }));

        format.Items.Add("Markdown");
        format.Items.Add("HTML source");
        format.Items.Add("Read");
        format.SelectedIndex = 2;
        proof.IsReadOnly = true;
        readingView.Content = Card(reading);
        AutomationProperties.SetName(readingView, "Reading proof");
        proofDoc.Header = "Document";
        proofEdition.Header = "Edition";
        format.Header = "View";
        var select = RustyUi.Pair(proofDoc, RustyUi.Cells((proofEdition, 1.3), (format, 1)), 575, .7);
        foreach (var picker in new[] { proofDoc, proofEdition, format })
            picker.SelectionChanged += (_, _) => { if (!binding) ClearProof(); };
        previousPage.Click += async (_, _) => await GuardAsync(() => WithSavedAsync(() => ProofAsync(proofPage - 1)));
        nextPage.Click += async (_, _) => await GuardAsync(() => WithSavedAsync(() => ProofAsync(proofPage + 1)));
        copyProof.Click += async (_, _) => await GuardAsync(() => WithSavedAsync(CopyMarkdownAsync));
        exportProof.Click += async (_, _) => await GuardAsync(() => WithSavedAsync(() => CopyAsync("export")));
        var footer = RustyUi.Toolbar(previousPage, nextPage, proofInfo);
        var surface = new Grid { Children = { proof, readingView, proofEmpty } };
        ClearProof();
        AddPage("Publish", "\uE749", Layout(1, select, surface, footer), ActivateAsync,
            RustyUi.Toolbar(Command("Build proof", () => ProofAsync(0), true), copyProof, exportProof));

        var backup = Card(new StackPanel { Spacing = 10, Children =
        {
            Heading("Save a library copy"), stats,
            Hint("A .writer backup includes all source text, documents and variants. It is not encrypted."),
            ActionButton("Back up", () => WithSavedAsync(() => CopyAsync("backup"), false), true)
        } });
        var restore = Card(new StackPanel { Spacing = 10, Children =
        {
            Heading("Restore from a file"),
            Hint("Review a trusted .writer backup before replacing the local library. Writer saves a separate copy of non-empty data first."),
            Command("Restore backup", RestoreAsync)
        } });
        var recovery = Card(new StackPanel { Spacing = 10, Children =
        {
            Heading("Local library"),
            Hint("Undo or redo the last library change. For typing changes, use Undo in the fragment editor."),
            RustyUi.Toolbar(Command("Undo or redo change", HistoryAsync), Command("Library location and recovery", RecoveryAsync))
        } });
        AddPage("Backups", "\uE896", new ScrollViewer { Content = new StackPanel
            { Spacing = 12, Children = { RustyUi.Pair(backup, restore, 620), recovery } } }, ActivateAsync);
        void Shortcut(VirtualKey key, Func<Task> action, bool shift = false)
        {
            var accelerator = new KeyboardAccelerator
            {
                Key = key, Modifiers = VirtualKeyModifiers.Control | (shift ? VirtualKeyModifiers.Shift : VirtualKeyModifiers.None)
            };
            accelerator.Invoked += async (_, e) =>
            {
                if (busy || hostDialog || hostCheckingClose) return;
                e.Handled = true;
                await GuardAsync(action);
            };
            Root.KeyboardAccelerators.Add(accelerator);
        }
        Shortcut(VirtualKey.S, FlushAsync);
        Shortcut(VirtualKey.N, () => WithSavedAsync(() => NameAsync("document")));
        Shortcut(VirtualKey.N, () => WithSavedAsync(() => NameAsync("fragment")), true);
        Shortcut(VirtualKey.I, () => WithSavedAsync(ImportAsync));
        Shortcut(VirtualKey.P, () => WithSavedAsync(OpenProofAsync));
        Shortcut(VirtualKey.F, () => WithSavedAsync(async () =>
        {
            GoTo(1);
            await RefreshAsync();
            filter.Focus(FocusState.Keyboard);
            filter.SelectAll();
        }));
        Shortcut(VirtualKey.K, () => WithSavedAsync(() => InsertAsync(true)));
        CanClosePreviewAsync = async () =>
        {
            if (busy) return false;
            if (Dirty)
            {
                try { await WithSavedAsync(() => Task.CompletedTask); }
                catch (PreviewException error)
                {
                    await WithSavedAsync(async () =>
                    {
                        if (await ConfirmAsync("This fragment could not be saved",
                            $"{error.Message}\n\nKeep Writer open to retry, or make a separate, unencrypted backup including current edits. Use More → Discard unsaved edits only if you no longer need the draft.", "Back up"))
                            await CopyAsync("backup");
                    }, false);
                    return false;
                }
            }
            return !Dirty;
        };
    }

    private async Task<bool> DialogAsync(string name, FrameworkElement control, string accept)
    {
        if (hostDialog) return false;
        hostDialog = true;
        try
        {
            var dialog = new ContentDialog { Title = name, XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Content = control,
                PrimaryButtonText = accept, CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Primary };
            return await dialog.ShowAsync() == ContentDialogResult.Primary;
        }
        finally { hostDialog = false; }
    }

    private void Changed()
    {
        if (binding || key == null || inherited) return;
        revision++;
        saveState.Text = "Pending changes";
        Title = "*Unsaved fragment — Rusty Writer";
        autosave.Stop();
        autosave.Start();
        ClearProof();
    }

    private object Edit() => new { key, title = title.Text, text = body.Text, edition };

    private async Task FlushAsync()
    {
        await writes.WaitAsync();
        try
        {
            if (!Dirty) return;
            autosave.Stop();
            long snapshot = revision;
            saveState.Text = "Saving…";
            await CallAsync(new { op = "save", edit = Edit() });
            saved = snapshot;
            saveState.Text = Dirty ? "Pending changes" : "Saved locally";
            if (!Dirty) Title = "Rusty Writer";
        }
        finally
        {
            if (saveState.Text == "Saving…") saveState.Text = "Not saved • retry or back up";
            writes.Release();
        }
    }

    private async Task WithSavedAsync(Func<Task> action, bool flush = true)
    {
        if (busy || hostDialog) return;
        busy = title.IsReadOnly = body.IsReadOnly = true;
        autosave.Stop();
        audience.IsEnabled = false;
        try
        {
            if (flush) await FlushAsync();
            else { await writes.WaitAsync(); writes.Release(); }
            await action();
        }
        finally
        {
            busy = false;
            title.IsReadOnly = key == null || edition != "" || hostClosing;
            body.IsReadOnly = key == null || inherited || hostClosing;
            if (!flush && Dirty) autosave.Start();
            audience.IsEnabled = true;
            binding = true;
            audience.SelectedItem = Display(edition);
            SelectDocument();
            fragments.SelectedItem = fragments.Items.OfType<ListViewItem>().FirstOrDefault(item => Equals(item.Tag, key));
            editions.SelectedItem = Display(edition);
            binding = false;
        }
    }

    private Task ActivateAsync() => WithSavedAsync(RefreshAsync);

    private async Task RecoveryAsync()
    {
        var profile = await CallAsync(new { op = "profile" });
        bool ready = profile.GetProperty("ready").GetBoolean();
        var path = new TextBlock { Text = profile.GetProperty("file").ToString(), TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
        var message = new StackPanel { Spacing = 10, Children =
        {
            Caption("Local library file"), RustyUi.Inset(path),
            new TextBlock
            {
                Text = ready ? "Reload the last copy on disk? This also clears the single undo step. Make a separate backup first if needed." :
                    "An unreadable library will not be replaced. Preserve it elsewhere before moving it aside. Then try again and restore a trusted .writer backup.",
                TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true
            }
        } };
        if (!await DialogAsync("Library recovery", new ScrollViewer { Content = message, MaxHeight = 300 },
            ready ? "Reload" : "Try again")) return;
        await RefreshAsync(reload: true);
        Notify("Loaded the library from disk.", InfoBarSeverity.Success);
    }

    private Task RefreshAsync() => RefreshAsync(reload: false);

    private async Task RefreshAsync(bool reload)
    {
        try { state = await CallAsync(new { op = "list", reload, confirmed = reload }); }
        catch (PreviewException) when (state.ValueKind == JsonValueKind.Undefined)
        {
            docTitle.Text = "Cannot open the library";
            stats.Text = "Use Library location and recovery to retry.";
            parts.Visibility = Visibility.Collapsed;
            partsEmpty.Child = Prompt("\uE7BA", "Check the library file", "Choose Library actions, then Library location and recovery to retry.");
            throw;
        }
        binding = true;
        try
        {
            documents.Items.Clear();
            proofDoc.Items.Clear();
            foreach (var d in state.GetProperty("documents").EnumerateArray())
            {
                string name = d.GetProperty("title").ToString();
                int count = d.GetProperty("parts").GetArrayLength();
                var item = new ListViewItem
                {
                    Tag = name, Content = RustyUi.Cells((RustyUi.Cell(name), 2.5),
                        (RustyUi.Cell($"{count:N0}", numeric: true, muted: true), 1))
                };
                AutomationProperties.SetName(item, $"{name}, {count} parts");
                documents.Items.Add(item);
                proofDoc.Items.Add(name);
            }
            if (doc == null || !proofDoc.Items.Contains(doc)) doc = proofDoc.Items.FirstOrDefault()?.ToString();
            proofDoc.SelectedItem = doc;
            SelectDocument();
            libraryPart.Items.Clear();
            insert.Items.Clear();
            foreach (var f in state.GetProperty("fragments").EnumerateArray())
            {
                string k = f.GetProperty("key").ToString();
                libraryPart.Items.Add(k);
                insert.Items.Add(k);
            }
            if (key == null || !insert.Items.Contains(key)) key = insert.Items.FirstOrDefault()?.ToString();
            foreach (var list in new[] { editions.Items, audience.Items, proofEdition.Items })
            {
                list.Clear();
                list.Add("Shared");
                foreach (var name in state.GetProperty("editions").EnumerateArray()) list.Add(name.ToString());
            }
            if (!audience.Items.Contains(Display(edition))) edition = "";
            editions.SelectedItem = proofEdition.SelectedItem = audience.SelectedItem = Display(edition);
            stats.Text = Counts(state) + $"  ·  {state.GetProperty("bytes").GetInt32() / 1024.0:N1} KiB of source";
            ClearProof();
            ShowParts();
            ShowFragments();
            ShowVariants();
        }
        finally { binding = false; }
        await LoadFragmentAsync(key, edition);
    }

    private static string Counts(JsonElement data) => $"{data.GetProperty("documents").GetArrayLength()} documents  ·  {data.GetProperty("fragments").GetArrayLength()} fragments  ·  {data.GetProperty("editions").GetArrayLength()} editions";

    private void SelectDocument() => documents.SelectedItem = documents.Items.OfType<ListViewItem>().FirstOrDefault(item => Equals(item.Tag, doc));

    private void ShowParts()
    {
        parts.Items.Clear();
        docTitle.Text = doc ?? "Reading order";
        ToolTipService.SetToolTip(docTitle, docTitle.Text);
        parts.Visibility = Visibility.Collapsed;
        partsEmpty.Visibility = Visibility.Visible;
        if (doc == null)
        {
            orderInfo.Text = "";
            partsEmpty.Child = Prompt("\uE8A5", "Create your first document",
                "Choose New document, or import Markdown through Library actions to assemble a document from files.");
            return;
        }
        var selected = state.GetProperty("documents").EnumerateArray().First(d => d.GetProperty("title").ToString() == doc);
        var sources = state.GetProperty("fragments").EnumerateArray().ToDictionary(f => f.GetProperty("key").ToString());
        foreach (var part in selected.GetProperty("parts").EnumerateArray())
        {
            string name = part.ToString();
            bool found = sources.TryGetValue(name, out var source);
            string title = found ? source.GetProperty("title").ToString() : "Replace this missing reference";
            string status = found ? VariantLabel(source) : "Missing";
            string number = $"{parts.Items.Count + 1:N0}";
            var item = new ListViewItem
            {
                Content = VersionRow(FragmentLabel(title, name), status, number),
                Tag = name
            };
            AutomationProperties.SetName(item, $"Part {number}, {title}, key {name}, {status}");
            parts.Items.Add(item);
        }
        orderInfo.Text = $"{Display(edition)}  ·  {parts.Items.Count:N0} {(parts.Items.Count == 1 ? "part" : "parts")}. Removing a part keeps the fragment.";
        if (parts.Items.Count == 0)
            partsEmpty.Child = Prompt("\uE70F", "Add the first part",
                "Choose Write part to create a fragment, or select a key below and append a fragment from the library.");
        else
        {
            partsEmpty.Visibility = Visibility.Collapsed;
            parts.Visibility = Visibility.Visible;
        }
    }

    private void ShowFragments()
    {
        if (state.ValueKind == JsonValueKind.Undefined) return;
        fragments.Items.Clear();
        foreach (var f in state.GetProperty("fragments").EnumerateArray())
        {
            string k = f.GetProperty("key").ToString(), name = f.GetProperty("title").ToString();
            if (!(k + " " + name).Contains(filter.Text, StringComparison.OrdinalIgnoreCase)) continue;
            var item = new ListViewItem { Tag = k, Content = FragmentLabel(name, k) };
            fragments.Items.Add(item);
            if (key == k) fragments.SelectedItem = item;
        }
        fragmentMatches.Text = fragments.Items.Count == 0 && filter.Text.Length > 0
            ? "No matches. Press Esc to clear." : $"{fragments.Items.Count:N0} of {insert.Items.Count:N0} fragments";
    }

    private async Task LoadFragmentAsync(string? next, string target)
    {
        var f = next == null ? default : await CallAsync(new { op = "get", key = next, edition = target });
        binding = true;
        try
        {
            saved = revision;
            Title = "Rusty Writer";
            key = next;
            edition = target;
            audience.SelectedItem = Display(edition);
            title.Text = key == null ? "" : f.GetProperty("title").ToString();
            body.Text = key == null ? "" : f.GetProperty("text").ToString();
            string status = key == null ? "" : f.GetProperty("state").ToString();
            inherited = edition != "" && status == "Shared";
            fragmentForm.Visibility = ShowIf(key != null);
            fragmentEmpty.Visibility = ShowIf(key == null);
            variantTools.Children.Clear();
            if (edition != "" && key != null)
            {
                if (inherited) variantTools.Children.Add(Command("Customize", () => VariantAsync("customize"), true));
                variantTools.Children.Add(Command("Omit", () => VariantAsync("omit")));
                if (!inherited) variantTools.Children.Add(Command("Use shared", () => VariantAsync("revert")));
            }
            variantTools.Visibility = ShowIf(variantTools.Children.Count > 0);
            fragmentInfo.Text = key == null ? "" :
                $"{{{{>{key}}}}}  ·  {(inherited ? "Inherited • customize to edit" : status)}  ·  {f.GetProperty("uses").GetArrayLength()} uses";
            saveState.Text = key == null ? "" : "Saved locally";
        }
        finally { binding = false; }
    }

    private string VariantLabel(JsonElement fragment) =>
        fragment.GetProperty("variants").TryGetProperty(edition, out var status) ? status.ToString() : "Shared";

    private void ShowVariants()
    {
        variants.Items.Clear();
        int overrides = 0;
        foreach (var f in state.GetProperty("fragments").EnumerateArray())
        {
            string k = f.GetProperty("key").ToString();
            string status = VariantLabel(f);
            if (status != "Shared") overrides++;
            string name = f.GetProperty("title").ToString();
            var item = new ListViewItem { Tag = k, Content = VersionRow(FragmentLabel(name, k), status) };
            AutomationProperties.SetName(item, $"Edit {name}, key {k}, {status}");
            variants.Items.Add(item);
        }
        variants.Visibility = ShowIf(variants.Items.Count > 0);
        variantsEmpty.Visibility = ShowIf(variants.Items.Count == 0);
        editionInfo.Text = edition == "" ? "Shared text is used by every edition unless a fragment is customized or omitted." :
            $"{edition}  ·  {overrides:N0} overrides across {variants.Items.Count:N0} fragments. Select a fragment to customize, omit or revert.";
    }

    private async Task EditAsync(string selected, string target)
    {
        await LoadFragmentAsync(selected, target);
        filter.Text = "";
        GoTo(1);
        body.Focus(FocusState.Programmatic);
    }

    private Task OpenPartAsync() => parts.SelectedItem is ListViewItem { Tag: string selected }
        ? EditAsync(selected, edition) : throw new InvalidOperationException("Select a part to edit.");

    private async Task RenameFragmentAsync()
    {
        if (key == null) throw new InvalidOperationException("Select a fragment.");
        var name = new TextBox { Header = $"Name for all editions · key: {key}", MaxLength = 80, Text = title.Text };
        if (!await DialogAsync("Rename fragment", name, "Rename")) return;
        await CallAsync(new { op = "renameFragment", key, name = name.Text });
        await RefreshAsync();
    }

    private async Task PartAsync(string op, int delta = 0)
    {
        int part = parts.SelectedIndex;
        if (op != "append" && part < 0) throw new InvalidOperationException("Choose a part first.");
        if (op is "append" or "replace" && libraryPart.SelectedItem == null)
            throw new InvalidOperationException("Choose a fragment first.");
        if (op is "detach" or "replace" && !await ConfirmAsync(op == "detach" ? "Remove this part?" : "Replace this part?",
                $"{doc}  ·  Part {part + 1}: {((ListViewItem)parts.SelectedItem).Tag}\n" +
                (op == "replace" ? $"Replace it with {libraryPart.SelectedItem}. " : "") + "The source fragments stay in the library.", "Continue")) return;
        await CallAsync(new { op, doc, key = libraryPart.SelectedItem as string, part, to = part + delta, confirmed = true });
        await RefreshAsync();
        parts.SelectedIndex = op == "append" ? parts.Items.Count - 1 : Math.Min(parts.Items.Count - 1, part + delta);
        if (parts.SelectedItem != null) parts.ScrollIntoView(parts.SelectedItem);
    }

    private async Task NameAsync(string op, bool rename = false, bool append = false)
    {
        if ((append || (rename && op == "document")) && doc == null) throw new InvalidOperationException("Select a document first.");
        if (rename && op == "edition" && edition == "") throw new InvalidOperationException("Select a named edition first.");
        var name = new TextBox { Header = "Name", MaxLength = 80, Text = rename ? (op == "edition" ? edition : doc ?? "") : "" };
        var id = new TextBox { Header = "Permanent key (optional)", PlaceholderText = "Generated from the name", MaxLength = 48 };
        var form = new StackPanel { Spacing = 10 };
        form.Children.Add(name);
        if (op == "fragment") form.Children.Add(id);
        var attach = new CheckBox { Content = $"Also append to {doc}", IsChecked = append };
        if (op == "fragment" && doc != null) form.Children.Add(attach);
        if (!await DialogAsync((rename ? "Rename " : "New ") + op, form, rename ? "Rename" : "Create")) return;
        string value = name.Text.Trim();
        var result = await CallAsync(new { op, name = value, doc = attach.IsChecked == true || (rename && op == "document") ? doc : null,
            edition = rename && op == "edition" ? edition : "", key = id.Text });
        if (op == "document") doc = value;
        else if (op == "edition") edition = value;
        else { key = result.GetProperty("key").ToString(); edition = ""; filter.Text = ""; }
        await RefreshAsync();
        GoTo(op switch { "document" => 0, "fragment" => 1, _ => 2 });
        if (op == "fragment") body.Focus(FocusState.Programmatic);
    }

    private async Task DeleteDocumentAsync()
    {
        if (doc == null) throw new InvalidOperationException("Select a document.");
        if (!await ConfirmAsync($"Delete “{doc}”?", "Remove its assembly order. Shared fragments and their variants are kept.", "Delete")) return;
        await CallAsync(new { op = "deleteDocument", doc, confirmed = true });
        await RefreshAsync();
    }

    private async Task HistoryAsync()
    {
        var history = await CallAsync(new { op = "history" });
        if (!history.GetProperty("available").GetBoolean())
            throw new InvalidOperationException("No reversible library change since the last source edit. Use Undo in the editor for text.");
        bool redo = history.GetProperty("redo").GetBoolean();
        string label = redo ? "Redo" : "Undo";
        if (!await ConfirmAsync($"{label} the last library change?", "This replaces the library with the other version of the last change. Exported files are unaffected.", label)) return;
        await CallAsync(new { op = redo ? "redo" : "undo", confirmed = true });
        await RefreshAsync();
        Notify($"{label} complete.", InfoBarSeverity.Success);
    }

    private async Task InsertAsync(bool choose)
    {
        if (hostIndex != 1 || key == null || inherited)
            throw new InvalidOperationException("Open an editable fragment first.");
        int caret = body.SelectionStart + body.SelectionLength;
        string? link = insert.SelectedItem as string;
        if (choose || link == null)
        {
            var picker = Picker("Fragment key");
            foreach (var f in state.GetProperty("fragments").EnumerateArray())
            {
                string candidate = f.GetProperty("key").ToString();
                if (candidate != key) picker.Items.Add(candidate);
            }
            if (picker.Items.Count == 0) throw new InvalidOperationException("Create another fragment to reference.");
            picker.SelectedIndex = 0;
            if (!await DialogAsync("Insert a reference", picker, "Insert")) return;
            link = (string)picker.SelectedItem;
        }
        if (link == key) throw new InvalidOperationException("Choose a different fragment to avoid a cycle.");
        body.IsReadOnly = false;
        body.Select(caret, 0);
        string token = "{{>" + link + "}}";
        body.SelectedText = token;
        body.Focus(FocusState.Programmatic);
    }

    private async Task VariantAsync(string op)
    {
        if (key == null) throw new InvalidOperationException("Select a fragment.");
        string prompt = op switch
        {
            "deleteFragment" => "Delete this fragment and all of its variants?",
            "omit" => "Replace this edition’s text with an empty override?",
            _ => "Discard this override and inherit the shared text?"
        };
        if (op != "customize" && !await ConfirmAsync(prompt, key, "Continue")) return;
        await CallAsync(new { op, key, edition, confirmed = true });
        await RefreshAsync();
    }

    private async Task RemoveEditionAsync()
    {
        if (edition == "") throw new InvalidOperationException("Select a named edition.");
        if (!await ConfirmAsync("Remove edition?", $"All variants for {edition} will be lost. Shared fragments are kept.", "Remove")) return;
        await CallAsync(new { op = "deleteEdition", edition, confirmed = true });
        edition = "";
        await RefreshAsync();
    }

    private void ClearProof()
    {
        proofPage = proofPages = 0;
        abbreviated = false;
        proof.Text = "";
        reading.Children.Clear();
        proof.Visibility = readingView.Visibility = Visibility.Collapsed;
        proofEmpty.Visibility = Visibility.Visible;
        previousPage.Visibility = nextPage.Visibility = Visibility.Collapsed;
        copyProof.IsEnabled = exportProof.IsEnabled = false;
        proofInfo.Text = "";
    }

    private async Task OpenProofAsync()
    {
        if (hostIndex != 3)
        {
            GoTo(3);
            await RefreshAsync();
        }
        await ProofAsync(0);
    }

    private async Task ProofAsync(int page)
    {
        if (page < 0 || (page > 0 && page >= proofPages)) return;
        string? document = proofDoc.SelectedItem as string;
        string audienceName = Named(proofEdition);
        int mode = format.SelectedIndex;
        ClearProof();
        var result = await CallAsync(new { op = "proof", doc = document, edition = audienceName, html = mode == 1, read = mode == 2, page });
        if (document != proofDoc.SelectedItem as string || Named(proofEdition) != audienceName || mode != format.SelectedIndex) return;
        proofPage = result.GetProperty("page").GetInt32();
        proofPages = result.GetProperty("pages").GetInt32();
        proofEmpty.Visibility = Visibility.Collapsed;
        proof.Visibility = ShowIf(mode != 2);
        if (mode == 2) ShowReading(result.GetProperty("reading"));
        else proof.Text = result.GetProperty("text").ToString();
        previousPage.Visibility = nextPage.Visibility = ShowIf(proofPages > 1);
        previousPage.IsEnabled = proofPage > 0;
        nextPage.IsEnabled = proofPage + 1 < proofPages;
        copyProof.IsEnabled = exportProof.IsEnabled = proofPages > 0 && !abbreviated;
        proofInfo.Margin = new Thickness(0, proofPages > 1 ? 8 : 0, 0, 0);
        proofInfo.Text = abbreviated ? "Sample only. Switch to Markdown to see all content." :
            $"{result.GetProperty("words").GetInt32():N0} words  ·  {result.GetProperty("bytes").GetInt32():N0} bytes  ·  Page {proofPage + 1} of {proofPages}";
    }

    private void ShowReading(JsonElement sample)
    {
        abbreviated = sample.GetProperty("abbreviated").GetBoolean();
        foreach (var block in sample.GetProperty("blocks").EnumerateArray())
        {
            if (block[0].TryGetProperty("rule", out _))
            {
                reading.Children.Add(new Border { Style = StyleFor("Card"), Padding = new Thickness(0),
                    BorderThickness = new Thickness(0, 1, 0, 0), CornerRadius = new CornerRadius(0) });
                continue;
            }
            var paragraph = new TextBlock
            {
                IsTextSelectionEnabled = true, TextWrapping = TextWrapping.Wrap,
                Margin = new Thickness(block[0].GetProperty("depth").GetInt32() * 12, 0, 12, 0)
            };
            foreach (var span in block.EnumerateArray())
            {
                int heading = span.GetProperty("heading").GetInt32();
                var run = new Run { Text = span.GetProperty("text").ToString(),
                    FontSize = heading switch { 1 => 24, 2 => 21, 3 => 19, _ => 16 } };
                if (heading > 0 || span.GetProperty("bold").GetBoolean()) run.FontWeight = Microsoft.UI.Text.FontWeights.Bold;
                if (span.GetProperty("italic").GetBoolean()) run.FontStyle = Windows.UI.Text.FontStyle.Italic;
                if (span.GetProperty("code").GetBoolean()) run.FontFamily = new FontFamily("Consolas");
                if (span.GetProperty("strike").GetBoolean()) run.TextDecorations = Windows.UI.Text.TextDecorations.Strikethrough;
                if (span.GetProperty("link").GetBoolean()) run.TextDecorations |= Windows.UI.Text.TextDecorations.Underline;
                paragraph.Inlines.Add(run);
            }
            reading.Children.Add(paragraph);
        }
        proof.Visibility = Visibility.Collapsed;
        readingView.Visibility = Visibility.Visible;
        readingView.ChangeView(null, 0, null, true);
    }

    private void CopyText(string text)
    {
        var data = new DataPackage();
        data.SetText(text);
        Clipboard.SetContent(data);
        Notify("Copied to the clipboard.", InfoBarSeverity.Success);
    }

    private async Task CopyMarkdownAsync()
    {
        if (proofPages == 0 || abbreviated) throw new InvalidOperationException("Review a full proof before copying.");
        if (!await ConfirmAsync("Copy the assembled Markdown?", "Includes expanded references and any raw markup. Clipboard history may retain a copy.", "Copy")) return;
        var result = await CallAsync(new { op = "copy", doc = proofDoc.SelectedItem as string, edition = Named(proofEdition) });
        CopyText(result.GetProperty("text").ToString());
    }

    private async Task CopyAsync(string op)
    {
        if (op == "export" && (proofPages == 0 || abbreviated)) throw new InvalidOperationException("Build and review a full Markdown or HTML proof first.");
        if (op == "source" && key == null) throw new InvalidOperationException("Choose a fragment.");
        bool html = op == "export" && format.SelectedIndex == 1;
        string ext = op == "backup" ? ".writer" : html ? ".html" : ".md";
        var picker = new Microsoft.Windows.Storage.Pickers.FileSavePicker(AppWindow.Id)
        {
            SuggestedFileName = op == "backup" ? "Writer library" : op == "source" ? key : "Publication", DefaultFileExtension = ext
        };
        picker.FileTypeChoices.Add("New file", ext switch
        {
            ".md" => new List<string> { ".md", ".markdown" },
            ".html" => new List<string> { ".html", ".htm" },
            _ => new List<string> { ext }
        });
        if ((await picker.PickSaveFileAsync())?.Path is not string path) return;
        if (!LocalInputPaths([path])) throw new InvalidOperationException("Choose a local file.");
        await CallAsync(new { op, path, key, doc = proofDoc.SelectedItem as string, html,
            edition = op == "export" ? Named(proofEdition) : edition, edit = Dirty ? Edit() : null });
        Notify("Saved a new copy.", InfoBarSeverity.Success);
    }

    private async Task RestoreAsync()
    {
        if (await OpenFileAsync(".writer") is not string path) return;
        await ReviewFilesAsync([path]);
    }

    partial void OnPreviewClosed() => autosave.Stop();
}
