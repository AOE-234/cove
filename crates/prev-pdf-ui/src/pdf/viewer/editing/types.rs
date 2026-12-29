use super::*;

/// How the annotation style changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StyleChange {
    Color(Option<Rgb>),
    Fill(Option<Rgb>),
    LineWidth(f32),
    Dashed(bool),
    Font(Font),
    FontSize(f32),
    TextColor(Rgb),
    Align(Align),
}

impl StyleChange {
    pub(super) fn apply(self, style: &mut Style) {
        match self {
            StyleChange::Color(color) => style.color = color,
            StyleChange::Fill(fill) => style.fill = fill,
            StyleChange::LineWidth(width) => style.line_width = width,
            StyleChange::Dashed(dashed) => style.dashed = dashed,
            StyleChange::Font(font) => style.font = font,
            StyleChange::FontSize(size) => style.font_size = size,
            StyleChange::TextColor(color) => style.text_color = color,
            StyleChange::Align(align) => style.align = align,
        }
    }

    pub(super) fn is_text(self) -> bool {
        matches!(
            self,
            StyleChange::Font(_)
                | StyleChange::FontSize(_)
                | StyleChange::TextColor(_)
                | StyleChange::Align(_)
        )
    }
}

#[derive(Debug, Clone)]
pub enum EditMessage {
    SetTool(Tool),
    Style(StyleChange),
    ToolSetting(ToolSetting, bool),
    PreviewToolSetting(ToolSetting, bool),
    ApplyPreview,
    Delete,
    Deselect,
    Undo,
    Redo,
    TextAction(text_editor::Action),
    TextMenu(Option<TextMenu>),
    /// Shows a `BoxStyle` or `TextRun` on the box without making it.
    TextHover(Option<Box<EditMessage>>),
    CustomSize(String),
    BoxStyle(StyleChange),
    ToggleWrap,
    /// Bold, italic or a color for the selected text of the box being
    /// typed in.
    TextRun(prev_pdf::rich::RunChange),
    CommitText,
    FinishCircleErase,
    ToggleNoteColors,
    NoteColor(Rgb),
    SetNoteColor {
        page: usize,
        id: String,
        color: Rgb,
    },
    NoteTitleAction(text_editor::Action),
    CreateContextText {
        page: usize,
        point: Point,
        note: bool,
    },
    PasteOnPage {
        page: usize,
        point: Point,
        clip: Box<crate::paste::Clip>,
    },
    FieldInput(String),
    CommitField,
    Choose(String),
    FieldAction(text_editor::Action),
    TabField(bool),
    FoundField(iced::widget::Id, Option<Box<(usize, Field)>>),
    StepChoice(bool),
    ToggleField,
    /// Places an image, such as a signature, on the current page.
    PlaceStamp {
        image: Arc<Bitmap>,
        subject: String,
        /// In points, where it is not that of any signature.
        width: Option<f32>,
    },
    /// Pastes an image at its own size where it fits: near a point of a
    /// page, in view or not, or in the middle of the view.
    PasteImage(Arc<Bitmap>, Option<(usize, Point)>),
    /// Pastes text as a text box, placed as images are.
    PasteText(String, Option<(usize, Point)>),
    LoupeRendered(Box<LoupeRender>),
    /// An area was copied, or could not be.
    Copied(Option<String>),
    /// The images of an annotation being moved or circle-erased: the page
    /// without it, and optionally the annotation alone, at this scale.
    Lifted(
        String,
        f32,
        Option<(ImageHandle, Option<ImageHandle>, Source)>,
    ),
    /// Those images, now on the GPU, so the first frame that shows them
    /// draws them together.
    LiftUploaded(String, f32, Option<(Allocation, Option<Allocation>)>),
    /// A render of an annotation being reshaped.
    Drafted(Box<DraftRender>),
    /// That render, now on the GPU.
    DraftUploaded(Box<DraftRender>, Option<Allocation>),
    /// A change an agent asks for, made as the markup tools make it, so
    /// it is one step of Undo.
    Agent(Box<AgentEdit>),
}

/// A change to an annotation that an agent asks for.
#[derive(Debug, Clone)]
pub enum AgentEdit {
    Add {
        page: usize,
        annotation: Annotation,
    },
    Change {
        page: usize,
        before: Box<Annotation>,
        after: Box<Annotation>,
    },
    Remove {
        page: usize,
        annotation: Annotation,
    },
    /// An image or drawing over `annotation`'s rect, such as a placed
    /// picture or signature.
    AddStamp {
        page: usize,
        annotation: Annotation,
        content: StampContent,
    },
    Field {
        page: usize,
        field: Box<Field>,
        value: String,
    },
    Pages(crate::pdf::history::PageChange),
    /// Moves pages to the gap before page `to`.
    MovePages {
        moving: Vec<usize>,
        to: usize,
    },
}
