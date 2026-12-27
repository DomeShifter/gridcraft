use super::printing;

type PickSave = Box<dyn Fn(&str) -> Option<String>>;
type OpenUrl = Box<dyn Fn(&str)>;
type CopyHtml = Box<dyn FnMut(&str, &str) -> Result<(), String>>;
type Download = Box<dyn Fn(&str, &[u8])>;
type HoldPdf = Box<dyn Fn(&super::SheetApp, &str, &serde_json::Value) -> bool>;
type PrintPdf = Box<dyn Fn(&[u8])>;

/// Host services the platform shell provides (file pickers, opening URLs).
#[derive(Default)]
pub struct Services {
    /// Desktop: discover configured printers on a worker.
    pub printers: Option<printing::Discover>,
    /// Desktop: submit the PDF with the chosen settings on a worker.
    pub print_native: Option<printing::Submit>,
    pub pick_open: Option<Box<dyn Fn() -> Option<String>>>,
    pub pick_save: Option<PickSave>,
    /// Native picture picker (PNG/JPEG), separate from workbook opening.
    pub pick_picture: Option<Box<dyn Fn() -> Option<String>>>,
    /// Browser picture picker. Each dialog owns its inbox, so canceled picks cannot
    /// insert into a subsequent dialog or open the image as a workbook.
    pub pick_picture_async: Option<Box<dyn Fn(Inbox)>>,
    pub open_url: Option<OpenUrl>,
    /// Publish HTML and its plain-text alternative together. `Ok` means the host owns the
    /// write (including any asynchronous fallback); an immediate error uses egui's text path.
    pub copy_html: Option<CopyHtml>,
    /// Read the HTML flavour of the system clipboard when the user pastes text, so cells the
    /// source spreadsheet recorded as numbers stay numbers ("Rp10,000.00" → 10000). `None` from
    /// the host pastes the plain text alone.
    pub paste_html: Option<Box<dyn FnMut() -> Option<String>>>,
    /// Read the system clipboard's plain text for the ribbon and menu Paste commands (Cmd/Ctrl+V
    /// gets it from egui's `Event::Paste`). `None` from the host, or no service (web), pastes
    /// GridCraft's own clipboard.
    pub paste_text: Option<Box<dyn FnMut() -> Option<String>>>,
    /// Read the picture on the system clipboard for the ribbon and menu Paste commands when it
    /// holds no text (Cmd/Ctrl+V gets it from egui's `Event::PasteImage`).
    pub paste_image: Option<Box<dyn FnMut() -> Option<image::RgbaImage>>>,
    /// Web: start an asynchronous read of the system clipboard for the ribbon and menu Paste
    /// commands. `true` means the host took over: it will hand the text (and HTML) to
    /// `paste_external` itself when the read finishes, and Paste does nothing now. `false` (or no
    /// service) pastes as before. Called inside the click, so the read keeps its user gesture.
    pub paste_start: Option<Box<dyn FnMut() -> bool>>,
    /// Web: deliver a file to the user (name, bytes).
    pub download: Option<Download>,
    /// Web: start an asynchronous file pick; the bytes arrive later in `inbox`.
    pub open_async: Option<Box<dyn Fn()>>,
    /// Files delivered asynchronously (name, bytes), opened on the next frame.
    pub inbox: Option<Inbox>,
    /// Web: hand PDF bytes to the browser's print flow directly (no download,
    /// no intermediate file) — opens the system print dialog on that PDF.
    pub print: Option<PrintPdf>,
    /// Prints and PDFs bring along the fonts of the screen ([`crate::print_fonts`]). Off: they are
    /// set in the standard fonts of a PDF reader.
    pub own_print_fonts: bool,
    /// Draws a letter none of the fonts has for a print, as the screen shows it.
    pub draw_letter: Option<gridcraft_engine::cmd::print::pdf::DrawLetter>,
    /// Asked before `file.print` or `file.exportPdf` (id, params) is run for a person. `true`: not
    /// now (a font is still coming); the host runs it later with `SheetApp::run_held_pdf`.
    pub hold_pdf: Option<HoldPdf>,
}

/// Shared queue of files read asynchronously (browser file picker, drag and drop).
pub type Inbox = std::sync::Arc<std::sync::Mutex<Vec<(String, Vec<u8>)>>>;

/// Which parts of the app's own window chrome are drawn. Everything is on by default; a host
/// that embeds the sheet in its own window (and owns files itself) can turn off the title bar
/// and the File tab, whose Backstage view then never opens. Not persisted: it describes the
/// host, not a user preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chrome {
    /// The title bar: AutoSave, Home, Save, Undo/Redo, the file name, Comments, Share, Search and
    /// the theme switch.
    pub title_bar: bool,
    /// The ribbon's File tab and the Backstage view it opens (also reached by keyboard and
    /// commands such as `ui.backstage`).
    pub file_tab: bool,
    /// The ribbon (its tabs and commands) and its key tips. A host that draws its own menus and
    /// toolbar turns it off; every command stays reachable through `Session::execute`.
    pub ribbon: bool,
    /// The sheet tab strip and the status bar under the grid. A host that draws its own sheet
    /// tabs and selection summary turns it off.
    pub sheet_tabs: bool,
    /// The prompt for a command's question ("There's already data here. Do you want to replace
    /// it?"). A host that draws its own dialogs turns it off and shows `SheetApp::macros.question`
    /// itself, answering with `macro_ui::answer`.
    pub questions: bool,
}

impl Default for Chrome {
    fn default() -> Self {
        Chrome { title_bar: true, file_tab: true, ribbon: true, sheet_tabs: true, questions: true }
    }
}
