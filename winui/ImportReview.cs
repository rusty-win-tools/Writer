using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Windows.ApplicationModel.DataTransfer;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private void EnableFileDrop()
    {
        Root.AllowDrop = true;
        Root.DragOver += (_, e) =>
        {
            if (!e.DataView.Contains(StandardDataFormats.StorageItems)) return;
            e.Handled = true;
            e.AcceptedOperation = busy || hostDialog || hostCheckingClose ? DataPackageOperation.None : DataPackageOperation.Copy;
            e.DragUIOverride.Caption = "Review Markdown files or one Writer backup";
        };
        Root.Drop += async (_, e) =>
        {
            if (!e.DataView.Contains(StandardDataFormats.StorageItems)) return;
            e.Handled = true;
            if (busy || hostDialog || hostCheckingClose) return;
            var deferral = e.GetDeferral();
            string[]? paths = null;
            try { await GuardAsync(async () => paths = (await e.DataView.GetStorageItemsAsync()).Select(f => f.Path).ToArray()); }
            finally { deferral.Complete(); }
            if (paths != null) await GuardAsync(() => WithSavedAsync(() => ReviewFilesAsync(paths)));
        };
    }

    private async Task ImportAsync()
    {
        var picker = new Microsoft.Windows.Storage.Pickers.FileOpenPicker(AppWindow.Id);
        picker.FileTypeFilter.Add(".md");
        picker.FileTypeFilter.Add(".markdown");
        var files = await picker.PickMultipleFilesAsync();
        if (files is { Count: > 0 }) await ReviewFilesAsync(files.Select(f => f.Path).ToArray());
    }

    private async Task ReviewFilesAsync(string[] paths)
    {
        if (!LocalInputPaths(paths))
            throw new InvalidOperationException("Choose up to 64 Markdown files or one .writer backup on a local drive.");
        if (paths.Any(p => Path.GetExtension(p).Equals(".writer", StringComparison.OrdinalIgnoreCase)))
        {
            if (paths.Length != 1) throw new InvalidOperationException("Review one Writer backup at a time, separately from Markdown.");
            var reviewed = await CallAsync(new { op = "inspect", path = paths[0] });
            if (!await ConfirmAsync("Replace the local library?",
                $"{paths[0]}\n{Counts(reviewed)}\nA non-empty previous library will be backed up before replacement.", "Restore"))
            {
                await CallAsync(new { op = "cancelReview" });
                return;
            }
            await CallAsync(new { op = "restore", confirmed = true });
            doc = key = null;
            edition = filter.Text = "";
            await RefreshAsync();
            GoTo(0);
            Notify("Library restored.", InfoBarSeverity.Success);
            return;
        }

        var result = await CallAsync(new { op = "reviewImport", paths });
        var queue = new ListView { MaxHeight = 220, ItemContainerStyle = StyleFor("ResultItem") };
        AutomationProperties.SetName(queue, "Files in import order");
        foreach (var row in result.GetProperty("rows").EnumerateArray())
        {
            var details = FragmentLabel(row.GetProperty("title").ToString(), row.GetProperty("key").ToString());
            if (row.GetProperty("links").GetBoolean()) details.Children.Add(Hint("Contains references"));
            var size = RustyUi.Cell($"{row.GetProperty("bytes").GetInt32() / 1024.0:N1} KiB", numeric: true, muted: true);
            var item = new ListViewItem
            {
                Tag = queue.Items.Count, Content = new StackPanel { Spacing = 3, Children =
                {
                    RustyUi.Cells((details, 3), (size, 1)),
                    RustyUi.Cell(row.GetProperty("sample").ToString().ReplaceLineEndings(" "), muted: true)
                } }
            };
            ToolTipService.SetToolTip(item, paths[queue.Items.Count]);
            queue.Items.Add(item);
        }
        queue.SelectedIndex = 0;
        Button Move(string label, int step)
        {
            var button = new Button { Content = label };
            void Update()
            {
                int i = queue.SelectedIndex;
                button.IsEnabled = i >= 0 && i + step >= 0 && i + step < queue.Items.Count && queue.Items.Count > 1;
            }
            Update();
            queue.SelectionChanged += (_, _) => Update();
            button.Click += (_, _) =>
            {
                int i = queue.SelectedIndex;
                if (i < 0 || i + step < 0 || i + step >= queue.Items.Count || (step == 0 && queue.Items.Count == 1)) return;
                var item = queue.Items[i];
                queue.Items.RemoveAt(i);
                if (step != 0) queue.Items.Insert(i + step, item);
                queue.SelectedIndex = Math.Min(i + step, queue.Items.Count - 1);
                queue.ScrollIntoView(queue.SelectedItem);
            };
            return button;
        }
        var mode = Picker("Import destination");
        mode.Header = "Destination";
        mode.Items.Add("Fragments only");
        mode.Items.Add("Create a new document");
        if (doc != null) mode.Items.Add($"Append to {doc}");
        mode.SelectedIndex = 0;
        var name = new TextBox { PlaceholderText = "New document name", MaxLength = 80, Visibility = Visibility.Collapsed };
        AutomationProperties.SetName(name, "New document name");
        mode.SelectionChanged += (_, _) => name.Visibility = ShowIf(mode.SelectedIndex == 1);
        var form = Layout(-1, Hint("Check keys and order. References can include existing library text in the proof. The originals stay unchanged."),
            queue, RustyUi.Toolbar(Move("Up", -1), Move("Down", 1), Move("Exclude", 0)), mode, name);
        if (!await DialogAsync("Review Markdown import", new ScrollViewer { Content = form, MaxHeight = 450 }, "Import"))
        {
            await CallAsync(new { op = "cancelReview" });
            return;
        }
        var order = queue.Items.OfType<ListViewItem>().Select(i => (int)i.Tag).ToArray();
        var added = await CallAsync(new
        {
            op = "import", order, confirmed = true, doc, name = name.Text,
            mode = mode.SelectedIndex switch { 1 => "document", 2 => "append", _ => "fragments" }
        });
        key = added.GetProperty("key").ToString();
        doc = added.GetProperty("doc").GetString() ?? doc;
        edition = filter.Text = "";
        await RefreshAsync();
        GoTo(mode.SelectedIndex == 0 ? 1 : 0);
        Notify($"Imported {added.GetProperty("count")} fragments.", InfoBarSeverity.Success);
    }
}
