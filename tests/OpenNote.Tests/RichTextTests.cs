using System.Windows;
using System.Windows.Documents;
using OpenNote.Views;

namespace OpenNote.Tests;

/// <summary>Round trips between stored note text and the editor's FlowDocument (needs an STA thread, like WPF).</summary>
public class RichTextTests
{
    static T OnSta<T>(Func<T> work)
    {
        T result = default!;
        Exception? error = null;
        var thread = new Thread(() =>
        {
            try { result = work(); }
            catch (Exception ex) { error = ex; }
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        thread.Join();
        if (error is not null)
            throw new AggregateException(error);
        return result;
    }

    [Theory]
    [InlineData("")]
    [InlineData("plain line")]
    [InlineData("Thứ Năm\r\n☐ Gửi CV\r\n☑ Ôn bài\r\n• Mua sữa")]
    [InlineData("a\r\n\r\n\r\nb\r\n")]                       // blank lines and a trailing newline survive
    [InlineData("tab\there and C:\\Users\\path")]
    [InlineData("**bold** and *italic* and ***both*** 2\\*3")]
    [InlineData("{red}red **bold**{/} and {blue}*blue*{/}")]
    [InlineData("{s}gone {red}red{/}{/s} stays\r\n☑ done {s}and struck{/s}")]
    public void LoadThenSave_GivesBackTheSameText(string text) =>
        Assert.Equal(text, OnSta(() =>
        {
            var doc = new FlowDocument();
            RichText.Load(doc, text);
            return RichText.Save(doc);
        }));

    [Fact]
    public void Formatting_AppliedInTheEditor_IsSavedAsMarkers() =>
        Assert.Equal("say **hello** to *you*", OnSta(() =>
        {
            var doc = new FlowDocument();
            RichText.Load(doc, "say hello to you");
            var p = (Paragraph)doc.Blocks.FirstBlock;
            new TextRange(RichText.PositionAt(p, 4), RichText.PositionAt(p, 9)).ApplyPropertyValue(TextElement.FontWeightProperty, FontWeights.Bold);
            new TextRange(RichText.PositionAt(p, 13), RichText.PositionAt(p, 16)).ApplyPropertyValue(TextElement.FontStyleProperty, FontStyles.Italic);
            return RichText.Save(doc);
        }));

    [Fact]
    public void Strikethrough_SurvivesTicking_AndTheTickedLineIsNeverSaved() =>
        Assert.Equal(("☑ a {s}b{/s} c", "☐ a {s}b{/s} c", "☐ {s}a{/s} {s}b{/s} c"), OnSta(() =>
        {
            var doc = new FlowDocument();
            RichText.Load(doc, "☐ a {s}b{/s} c");
            var p = (Paragraph)doc.Blocks.FirstBlock;
            void Box(char box)
            {
                new TextRange(RichText.PositionAt(p, 0), RichText.PositionAt(p, 1)).Text = box.ToString();
                RichText.MarkDoneItems(p);
            }
            Box('☑');
            var ticked = RichText.Save(doc);
            Assert.All(p.Inlines.OfType<Run>().Where(r => !r.Text.Contains('☑')), r => Assert.NotEmpty(r.TextDecorations));
            Box('☐');
            var open = RichText.Save(doc);
            // Struck in another app after an open box: the user's own.
            new TextRange(RichText.PositionAt(p, 2), RichText.PositionAt(p, 3)).ApplyPropertyValue(Inline.TextDecorationsProperty, TextDecorations.Strikethrough);
            // Pasting takes any strikethrough (Word's), but not the one a ticked box draws.
            var pasted = string.Concat(Core.InlineMarkup.Write(RichText.Spans(doc)));
            return (ticked, open, pasted);
        }));

    [Fact]
    public void Offsets_MapAcrossStyledRuns() =>
        Assert.Equal(("ab**cd**ef", 3, 'd'), OnSta(() =>
        {
            var doc = new FlowDocument();
            RichText.Load(doc, "ab**cd**ef");
            var p = (Paragraph)doc.Blocks.FirstBlock;
            var at3 = RichText.PositionAt(p, 3);
            var next = at3.GetTextInRun(LogicalDirection.Forward)[0];
            return (RichText.Save(doc), RichText.CharOffset(p, at3), next);
        }));

    [Fact]
    public void DoneItems_AreStruckThrough_OpenOnesAndTheBoxAreNot() =>
        Assert.Equal("open:False done-box:False done-text:True saved:☐ eggs\r\n☑ **milk**", OnSta(() =>
        {
            var doc = new FlowDocument();
            RichText.Load(doc, "☐ eggs\n☑ **milk**");
            static bool Struck(TextPointer at) => at.Parent is Inline run && run.TextDecorations?.Count > 0;
            var open = (Paragraph)doc.Blocks.FirstBlock;
            var done = (Paragraph)doc.Blocks.LastBlock;
            return $"open:{Struck(RichText.PositionAt(open, 3))} done-box:{Struck(RichText.PositionAt(done, 1))} "
                + $"done-text:{Struck(RichText.PositionAt(done, 3))} saved:{RichText.Save(doc)}";
        }));

    [Fact]
    public void PlainText_IsWhatListLogicSees() =>
        Assert.Equal("☐ buy milk", OnSta(() =>
        {
            var doc = new FlowDocument();
            RichText.Load(doc, "☐ buy **milk**");
            return RichText.PlainText((Paragraph)doc.Blocks.FirstBlock);
        }));

    [Fact]
    public void TextColor_FollowsThePaper_AndNoColorIsCleared() =>
        Assert.Equal("light:#FFC62828 dark:#FFFF8A80 cleared:True saved:{red}x{/}y", OnSta(() =>
        {
            var doc = new FlowDocument();
            RichText.Load(doc, "{red}x{/}y");
            var p = (Paragraph)doc.Blocks.FirstBlock;
            var light = p.Inlines.FirstInline.Foreground.ToString();
            RichText.FixTextColors(doc, darkPaper: true);
            var dark = p.Inlines.FirstInline.Foreground.ToString();
            // "No color" puts the ink on the text; fixing takes it off, so the text follows the note's ink again.
            new TextRange(RichText.PositionAt(p, 1), RichText.PositionAt(p, 2)).ApplyPropertyValue(TextElement.ForegroundProperty, System.Windows.Media.Brushes.Black);
            RichText.FixTextColors(doc, darkPaper: true);
            bool cleared = p.Inlines.LastInline.ReadLocalValue(TextElement.ForegroundProperty) == DependencyProperty.UnsetValue;
            return $"light:{light} dark:{dark} cleared:{cleared} saved:{RichText.Save(doc)}";
        }));
}
