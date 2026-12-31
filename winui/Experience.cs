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
    private readonly ComboBox libraryPart = Picker("Fragment to append or replace");
    private readonly ComboBox insert = Picker("Fragment to reference");
    private readonly ComboBox audience = Picker("Edition to edit");
    private readonly ComboBox proofDoc = Picker("Document to publish");
    private readonly ComboBox proofEdition = Picker("Edition to publish");
    private readonly ComboBox format = Picker("Output format");
    private readonly TextBox filter = new() { PlaceholderText = "Find by name or key" };
    private readonly TextBox title = new() { MaxLength = 80, PlaceholderText = "Fragment name", FontSize = 18 };
    private readonly TextBox body = Editor("Write Markdown or insert a reference…");
    private readonly TextBox proof = Editor("Build a proof to check references and review the assembled edition.");
    private readonly StackPanel reading = new() { Spacing = 12 };
    private readonly ScrollViewer readingView = new() { Visibility = Visibility.Collapsed };
    private readonly TextBlock docTitle = Heading("Opening library…");
    private readonly TextBlock fragmentInfo = Caption("");
    private readonly TextBlock saveState = Caption("");
    private readonly TextBlock editionInfo = Caption("");
    private readonly TextBlock stats = Caption("");
    private readonly TextBlock proofInfo = Caption("");
    private readonly StackPanel variants = new() { Spacing = 8 };
    private readonly StackPanel variantTools = Bar();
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
        var list = new ListView { IsItemClickEnabled = true };
        AutomationProperties.SetName(list, name);
        return list;
    }

    private static ComboBox Picker(string label)
    {
        var combo = new ComboBox { PlaceholderText = label, HorizontalAlignment = HorizontalAlignment.Stretch };
        AutomationProperties.SetName(combo, label);
        return combo;
    }

    private static StackPanel Bar(params FrameworkElement[] items)
    {
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7 };
        foreach (var item in items) row.Children.Add(item);
        return row;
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

    private static Grid Split(FrameworkElement left, FrameworkElement right)
    {
        var grid = new Grid { ColumnSpacing = 12 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star), MinWidth = 210, MaxWidth = 300 });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(2, GridUnitType.Star) });
        grid.Children.Add(Card(left));
        var detail = Card(right);
        Grid.SetColumn(detail, 1);
        grid.Children.Add(detail);
        return grid;
    }

    private Button Command(string text, Func<Task> run, bool primary = false) =>
        ActionButton(text, () => WithSavedAsync(run), primary);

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
        var order = Layout(2, Row(docTitle, new TextBlock(), Command("Proof", OpenProofAsync)),
            Caption("Select a part to edit or reorder. Removing it keeps the fragment."),
            parts, Bar(Command("Edit part", OpenPartAsync), Command("Up", () => PartAsync("move", -1)),
                Command("Down", () => PartAsync("move", 1)), Command("Remove", () => PartAsync("detach"))),
            Row(new TextBlock(), libraryPart, Bar(Command("Append", () => PartAsync("append")), Command("Replace", () => PartAsync("replace")))));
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
        AddPage("Documents", "\uE8A5", Split(Layout(1, Heading("Library"), documents,
            new Button { Content = "Library actions", Flyout = docActions }), order), ActivateAsync,
            Bar(Command("Rename", () => NameAsync("document", true)), Command("Write part", () => NameAsync("fragment", append: true)),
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
            doc = e.ClickedItem.ToString();
            ShowParts();
            return Task.CompletedTask;
        }));

        variantTools.Children.Add(Command("Customize", () => VariantAsync("customize")));
        variantTools.Children.Add(Command("Omit", () => VariantAsync("omit")));
        variantTools.Children.Add(Command("Use shared", () => VariantAsync("revert")));
        var tools = new MenuFlyout();
        void More(string text, Func<Task> action)
        {
            var item = new MenuFlyoutItem { Text = text };
            item.Click += async (_, _) => await GuardAsync(action);
            tools.Items.Add(item);
        }
        More("Undo typing", () => { if (!busy && !body.IsReadOnly) body.Undo(); return Task.CompletedTask; });
        More("Redo typing", () => { if (!busy && !body.IsReadOnly) body.Redo(); return Task.CompletedTask; });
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
        More("Discard unsaved edits", () => WithSavedAsync(async () =>
        {
            if (Dirty && await ConfirmAsync("Discard unsaved edits?", "Return to the last saved version of this fragment.", "Discard"))
                await LoadFragmentAsync(key, edition);
        }, false));
        More("Delete unused fragment", () => WithSavedAsync(() => VariantAsync("deleteFragment")));
        var editor = Layout(3, title, Row(new TextBlock(), audience, variantTools), fragmentInfo, body,
            Row(new TextBlock(), insert, Command("Insert link", () => InsertAsync(false))),
            Row(new TextBlock(), saveState, Bar(new Button { Content = "More", Flyout = tools }, ActionButton("Save", FlushAsync, true))));
        AddPage("Fragments", "\uE8F1", Split(Layout(1, filter, fragments), editor), ActivateAsync,
            Bar(Command("Import Markdown", ImportAsync), Command("New fragment", () => NameAsync("fragment"), true)));
        fragments.ItemClick += async (_, e) =>
        {
            if (e.ClickedItem is ListViewItem { Tag: string selected })
                await GuardAsync(() => WithSavedAsync(() => LoadFragmentAsync(selected, edition)));
        };
        filter.TextChanging += (_, _) => ShowFragments();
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

        var variantView = Layout(2, Heading("Overrides"), editionInfo, new ScrollViewer { Content = variants });
        AddPage("Editions", "\uE8B7", Split(Layout(1, Heading("Audiences"), editions), variantView), ActivateAsync,
            Bar(Command("Proof", OpenProofAsync), Command("Rename", () => NameAsync("edition", true)), Command("Remove", RemoveEditionAsync),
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
        readingView.Content = reading;
        var select = new Grid { ColumnSpacing = 8 };
        foreach (var picker in new[] { proofDoc, proofEdition, format })
        {
            Grid.SetColumn(picker, select.ColumnDefinitions.Count);
            select.ColumnDefinitions.Add(new ColumnDefinition());
            select.Children.Add(picker);
            picker.SelectionChanged += (_, _) => { if (!binding) ClearProof(); };
        }
        var footer = Row(new TextBlock(), proofInfo, Bar(Command("Previous", () => ProofAsync(proofPage - 1)),
            Command("Next", () => ProofAsync(proofPage + 1))));
        var surface = new Grid { Children = { proof, readingView } };
        AddPage("Publish", "\uE749", Layout(1, select, surface, footer), ActivateAsync,
            Bar(Command("Build proof", () => ProofAsync(0), true), Command("Copy Markdown", CopyMarkdownAsync),
                Command("Export", () => CopyAsync("export"))));
        var library = new StackPanel { Spacing = 12 };
        library.Children.Add(Heading("Local library"));
        library.Children.Add(stats);
        library.Children.Add(new TextBlock { Text = "Backups include source text, documents and all variants. They are not encrypted. Restoring a backup replaces this preview library and first saves a separate copy of non-empty data.", TextWrapping = TextWrapping.Wrap });
        library.Children.Add(Bar(ActionButton("Back up", () => WithSavedAsync(() => CopyAsync("backup"), false), true),
            Command("Restore backup", RestoreAsync), Command("Undo or redo change", HistoryAsync)));
        library.Children.Add(Command("Library location and recovery", RecoveryAsync));
        AddPage("Backups", "\uE896", new ScrollViewer { Content = Card(library) }, ActivateAsync);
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
            documents.SelectedItem = doc;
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
        var message = new TextBlock
        {
            Text = $"Live preview library:\n{profile.GetProperty("file")}\n\n" +
                (ready ? "Reload the last copy on disk? This also clears the single undo step. Make a separate backup first if needed." :
                    "An unreadable library will not be replaced. Preserve it elsewhere before moving it aside. Then try again and restore a trusted .writer backup."),
            TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true
        };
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
                documents.Items.Add(name);
                proofDoc.Items.Add(name);
            }
            if (doc == null || !documents.Items.Contains(doc)) doc = documents.Items.FirstOrDefault()?.ToString();
            documents.SelectedItem = proofDoc.SelectedItem = doc;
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

    private void ShowParts()
    {
        parts.Items.Clear();
        docTitle.Text = doc ?? "Create your first document";
        if (doc == null) return;
        var selected = state.GetProperty("documents").EnumerateArray().First(d => d.GetProperty("title").ToString() == doc);
        var sources = state.GetProperty("fragments").EnumerateArray().ToDictionary(f => f.GetProperty("key").ToString());
        foreach (var part in selected.GetProperty("parts").EnumerateArray())
        {
            string name = part.ToString();
            bool found = sources.TryGetValue(name, out var source);
            string title = found ? source.GetProperty("title").ToString() : "Missing fragment · replace this reference";
            string status = found ? $"  ·  {Display(edition)}: {VariantLabel(source)}" : "";
            parts.Items.Add(new ListViewItem
            {
                Content = Layout(-1, Label($"{parts.Items.Count + 1}.   {title}"), Caption($"{{{{>{name}}}}}{status}")),
                Tag = name, HorizontalContentAlignment = HorizontalAlignment.Stretch
            });
        }
        if (parts.Items.Count == 0) docTitle.Text += "  ·  Write or append a part";
    }

    private void ShowFragments()
    {
        if (state.ValueKind == JsonValueKind.Undefined) return;
        fragments.Items.Clear();
        foreach (var f in state.GetProperty("fragments").EnumerateArray())
        {
            string k = f.GetProperty("key").ToString(), name = f.GetProperty("title").ToString();
            if (!(k + " " + name).Contains(filter.Text, StringComparison.OrdinalIgnoreCase)) continue;
            var item = new ListViewItem { Tag = k, Content = Layout(-1, Label(name), Caption(k)) };
            fragments.Items.Add(item);
            if (key == k) fragments.SelectedItem = item;
        }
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
            variantTools.Visibility = ShowIf(edition != "" && key != null);
            fragmentInfo.Text = key == null ? "Create or import a fragment to begin." :
                $"{{{{>{key}}}}}  ·  {(inherited ? "Inherited • customize to edit" : status)}  ·  {f.GetProperty("uses").GetArrayLength()} uses";
            saveState.Text = key == null ? "" : "Saved locally";
        }
        finally { binding = false; }
    }

    private string VariantLabel(JsonElement fragment) =>
        fragment.GetProperty("variants").TryGetProperty(edition, out var status) ? status.ToString() : "Shared";

    private void ShowVariants()
    {
        variants.Children.Clear();
        int overrides = 0;
        foreach (var f in state.GetProperty("fragments").EnumerateArray())
        {
            string k = f.GetProperty("key").ToString();
            string status = VariantLabel(f);
            if (status != "Shared") overrides++;
            string text = $"{f.GetProperty("title")}  ·  {status}";
            variants.Children.Add(Command(text, () => EditAsync(k, edition)));
        }
        editionInfo.Text = variants.Children.Count == 0 ? "Create a fragment before customizing an edition." :
            edition == "" ? "Select a named edition to review overrides." : $"{overrides} overrides  ·  Select a fragment to customize, omit or revert.";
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
        proof.Visibility = Visibility.Visible;
        readingView.Visibility = Visibility.Collapsed;
        proofInfo.Text = "Review the full output before exporting.";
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
        if (mode == 2) ShowReading(result.GetProperty("reading"));
        else proof.Text = result.GetProperty("text").ToString();
        proofInfo.Text = abbreviated ? "Sample only. Switch to Markdown to see all content." :
            $"{result.GetProperty("words")} words  ·  {result.GetProperty("bytes")} bytes  ·  Page {proofPage + 1} of {proofPages}";
    }

    private void ShowReading(JsonElement sample)
    {
        abbreviated = sample.GetProperty("abbreviated").GetBoolean();
        foreach (var block in sample.GetProperty("blocks").EnumerateArray())
        {
            if (block[0].TryGetProperty("rule", out _))
            {
                reading.Children.Add(new Border { Height = 1, Background = (Brush)Application.Current.Resources["DividerStrokeColorDefaultBrush"] });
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
                    FontSize = heading switch { 1 => 28, 2 => 23, 3 => 20, _ => 16 } };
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
