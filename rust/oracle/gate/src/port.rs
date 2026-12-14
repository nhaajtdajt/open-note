//! The Rust port of `Facade.cs`: every function is the one of the same name in
//! `facade.rs`, which calls opennote-core.

#![forbid(unsafe_code)]

#[path = "facade.rs"]
#[allow(dead_code)]
mod facade;

fn ints(numbers: Vec<i64>) -> Vec<i32> {
    numbers.into_iter().map(|n| n as i32).collect()
}

/// Port of `MarkupParse` (`facade/Facade.cs:42`).
pub fn markup_parse(text: String) -> Result<String, String> {
    Ok(facade::markup_parse(&text))
}

/// Port of `MarkupWrite` (`facade/Facade.cs:45`).
pub fn markup_write(texts: Vec<String>, styles: Vec<i64>) -> Result<String, String> {
    Ok(facade::markup_write(&texts, &ints(styles)))
}

/// Port of `MarkupRewrite` (`facade/Facade.cs:57`).
pub fn markup_rewrite(text: String) -> Result<String, String> {
    Ok(facade::markup_rewrite(&text))
}

/// Port of `MarkupStrip` (`facade/Facade.cs:58`).
pub fn markup_strip(text: String) -> Result<String, String> {
    Ok(facade::markup_strip(&text))
}

/// Port of `MarkupFromVersion1` (`facade/Facade.cs:59`).
pub fn markup_from_version1(text: String) -> Result<String, String> {
    Ok(facade::markup_from_version1(&text))
}

/// Port of `ChecklistToggle` (`facade/Facade.cs:65`).
pub fn checklist_toggle(text: String, caret: i64) -> Result<String, String> {
    Ok(facade::checklist_toggle(&text, caret as i32))
}

/// Port of `ChecklistEnter` (`facade/Facade.cs:66`).
pub fn checklist_enter(text: String, caret: i64) -> Result<String, String> {
    Ok(facade::checklist_enter(&text, caret as i32))
}

/// Port of `ChecklistIsBoxAt` (`facade/Facade.cs:67`).
pub fn checklist_is_box_at(text: String, index: i64) -> Result<bool, String> {
    Ok(facade::checklist_is_box_at(&text, index as i32))
}

/// Port of `ChecklistItems` (`facade/Facade.cs:68`).
pub fn checklist_items(text: String) -> Result<String, String> {
    Ok(facade::checklist_items(&text))
}

/// Port of `QuickInsertExpand` (`facade/Facade.cs:69`).
pub fn quick_insert_expand(text: String, caret: i64, typed: String) -> Result<String, String> {
    Ok(facade::quick_insert_expand(&text, caret as i32, &typed))
}

/// Port of `LooksVietnamese` (`facade/Facade.cs:74`).
pub fn looks_vietnamese(text: String) -> Result<bool, String> {
    Ok(facade::looks_vietnamese(&text))
}

/// Port of `LanguageOf` (`facade/Facade.cs:75`).
pub fn language_of(text: String, native: String, learning: String) -> Result<String, String> {
    Ok(facade::language_of(&text, &native, &learning))
}

/// Port of `LanguageGuess` (`facade/Facade.cs:76`).
pub fn language_guess(display: String, format: String) -> Result<String, String> {
    Ok(facade::language_guess(&display, &format))
}

/// Port of `UiText` (`facade/Facade.cs:78`).
pub fn ui_text(language: String, english: String, args: Vec<String>) -> Result<String, String> {
    Ok(facade::ui_text(&language, &english, &args))
}

/// Port of `Hotkey` (`facade/Facade.cs:97`).
pub fn hotkey(text: String) -> Result<String, String> {
    Ok(facade::hotkey(&text))
}

/// Port of `SearchMatches` (`facade/Facade.cs:98`).
pub fn search_matches(text: String, query: String) -> Result<bool, String> {
    Ok(facade::search_matches(&text, &query))
}

/// Port of `PaletteOf` (`facade/Facade.cs:99`).
pub fn palette_of(hex: String) -> Result<String, String> {
    Ok(facade::palette_of(&hex))
}

/// Port of `PaletteMix` (`facade/Facade.cs:101`).
pub fn palette_mix(from: i64, to: i64, t: f64) -> Result<String, String> {
    Ok(facade::palette_mix(from as i32, to as i32, t))
}

/// Port of `ImageLine` (`facade/Facade.cs:104`).
pub fn image_line(line: String) -> Result<String, String> {
    Ok(facade::image_line(&line))
}

/// Port of `ImageFullPath` (`facade/Facade.cs:105`).
pub fn image_full_path(path: String) -> Result<String, String> {
    Ok(facade::image_full_path(&path))
}

/// Port of `IsFlower` (`facade/Facade.cs:106`).
pub fn is_flower(mark: String) -> Result<bool, String> {
    Ok(facade::is_flower(&mark))
}

/// Port of `SizeNext` (`facade/Facade.cs:108`).
pub fn size_next(width: i64, height: i64, restore_width: i64, restore_height: i64) -> Result<String, String> {
    Ok(facade::size_next(width as i32, height as i32, restore_width as i32, restore_height as i32))
}

/// Port of `OnScreen` (`facade/Facade.cs:117`).
pub fn on_screen(note: Vec<i64>, areas: Vec<i64>, min_visible: i64, top_inset: i64) -> Result<String, String> {
    Ok(facade::on_screen(&ints(note), &ints(areas), min_visible as i32, top_inset as i32))
}

/// Port of `ThrowSpeed` (`facade/Facade.cs:134`).
pub fn throw_speed(samples: Vec<f64>, release_ms: f64) -> Result<String, String> {
    Ok(facade::throw_speed(&samples, release_ms))
}

/// Port of `ShakeTurns` (`facade/Facade.cs:142`).
pub fn shake_turns(samples: Vec<f64>, min_stroke: f64) -> Result<String, String> {
    Ok(facade::shake_turns(&samples, min_stroke))
}

/// Port of `FlightPath` (`facade/Facade.cs:151`).
pub fn flight_path(start: Vec<f64>, steps: Vec<f64>) -> Result<String, String> {
    Ok(facade::flight_path(&start, &steps))
}

/// Port of `WaveHeaders` (`facade/Facade.cs:167`).
pub fn wave_headers(data_bytes: Vec<i64>) -> Result<String, String> {
    Ok(facade::wave_headers(&ints(data_bytes)))
}

/// Port of `Waveform` (`facade/Facade.cs:169`).
pub fn waveform(file: Vec<i64>, bars: i64) -> Result<String, String> {
    Ok(facade::waveform(&ints(file), bars as i32))
}

/// Port of `NotesFile` (`facade/Facade.cs:224`).
pub fn notes_file(json: String) -> Result<String, String> {
    Ok(facade::notes_file(&json))
}

/// Port of `NoteTexts` (`facade/Facade.cs:244`).
pub fn note_texts(json: String) -> Result<String, String> {
    Ok(facade::note_texts(&json))
}

/// Port of `SettingsFile` (`facade/Facade.cs:249`).
pub fn settings_file(json: String) -> Result<String, String> {
    Ok(facade::settings_file(&json))
}

/// Port of `OnoteWrite` (`facade/Facade.cs:269`).
pub fn onote_write(notes_json: String, picture: Vec<i64>) -> Result<String, String> {
    Ok(facade::onote_write(&notes_json, &ints(picture)))
}

/// Port of `OnoteRead` (`facade/Facade.cs:286`).
pub fn onote_read(json: String) -> Result<String, String> {
    Ok(facade::onote_read(&json))
}

/// Port of `DateText` (`facade/Facade.cs:307`).
pub fn date_text(text: String) -> Result<String, String> {
    Ok(facade::date_text(&text))
}

/// Port of `TabsAfter` (`facade/Facade.cs:321`).
pub fn tabs_after(operations: Vec<i64>) -> Result<String, String> {
    Ok(facade::tabs_after(&ints(operations)))
}

/// Port of `AiContextOf` (`facade/Facade.cs:347`).
pub fn ai_context_of(title: String, before: String) -> Result<String, String> {
    Ok(facade::ai_context_of(&title, &before))
}

/// Port of `AiMessage` (`facade/Facade.cs:348`).
pub fn ai_message(text: String, context: String) -> Result<String, String> {
    Ok(facade::ai_message(&text, &context))
}

/// Port of `AiInstructions` (`facade/Facade.cs:349`).
pub fn ai_instructions(native: String, learning: String) -> Result<String, String> {
    Ok(facade::ai_instructions(&native, &learning))
}

/// Port of `AiExtract` (`facade/Facade.cs:350`).
pub fn ai_extract(answer: String) -> Result<String, String> {
    Ok(facade::ai_extract(&answer))
}

/// Port of `AiVerdict` (`facade/Facade.cs:351`).
pub fn ai_verdict(word: String) -> Result<String, String> {
    Ok(facade::ai_verdict(&word))
}

/// Port of `AiParse` (`facade/Facade.cs:356`).
pub fn ai_parse(gemini: bool, response: String) -> Result<String, String> {
    Ok(facade::ai_parse(gemini, &response))
}

/// Port of `AiCorrect` (`facade/Facade.cs:382`).
pub fn ai_correct(keys: Vec<String>, models: Vec<String>, text: String, statuses: Vec<i64>, body: String) -> Result<String, String> {
    Ok(facade::ai_correct(&keys, &models, &text, &ints(statuses), &body))
}

/// Port of `GeminiKeys` (`facade/Facade.cs:420`).
pub fn gemini_keys(text: String) -> Result<Vec<String>, String> {
    Ok(facade::gemini_keys(&text))
}

/// Port of `GeminiMask` (`facade/Facade.cs:421`).
pub fn gemini_mask(key: String) -> Result<String, String> {
    Ok(facade::gemini_mask(&key))
}

/// Port of `AgentText` (`facade/Facade.cs:425`).
pub fn agent_text(text: String) -> Result<String, String> {
    Ok(facade::agent_text(&text))
}

/// Port of `AgentRun` (`facade/Facade.cs:428`).
pub fn agent_run(notes_json: String, args: Vec<String>, style: String, allowed: bool) -> Result<String, String> {
    Ok(facade::agent_run(&notes_json, &args, &style, allowed))
}
