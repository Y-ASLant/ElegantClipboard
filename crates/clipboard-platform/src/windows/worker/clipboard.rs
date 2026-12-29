use super::super::{
    capture::lock_capture_state,
    file_actions::{item_paths_for_action, plain_text_for_copy, prepare_copy_mode},
};
use super::clipboard_write::{
    rich_clipboard_matches, rtf_clipboard_matches, verified_copy_sequence, write_image_with_file,
    write_rich_clipboard, write_rtf_locked, write_with_extras,
};
use super::{Event, Worker, clipboard_content::rtf_for_copy};
use ::windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use anyhow::{Context, Result, anyhow, bail};
use clipboard_core::History;
use clipboard_rs::{Clipboard, ClipboardContent, ClipboardContext, common::ContentData};
use std::{path::Path, thread};

use crate::service::protocol::{CopyMode, CopyPurpose};
use crate::service::read_html::{HTML_FORMAT, cf_html_for_write};

impl Worker {
    pub(super) fn handle_merge(&mut self, ids: Vec<i64>, purpose: CopyPurpose) -> Result<()> {
        self.clipboard_stash = None;
        let item_count = ids.len();
        let merged = self.history.merge_content(&ids)?;
        let mut state = lock_capture_state(&self.state)?;
        let clipboard_sequence =
            write_merged_clipboard(&self.clipboard, &merged, &mut state.ignored_sequence)?;
        drop(state);
        self.send_event(Event::Merged {
            purpose,
            clipboard_sequence,
            item_count,
        })
    }

    pub(super) fn handle_copy(
        &mut self,
        id: i64,
        mode: CopyMode,
        purpose: CopyPurpose,
    ) -> Result<()> {
        self.clipboard_stash = None;
        let mut item = self.history.item(id)?;
        let mode = prepare_copy_mode(mode, &mut item)?;
        let plain_text = match mode {
            CopyMode::PlainText => Some(plain_text_for_copy(&item).map(|text| text.into_owned())),
            CopyMode::Transform(transform) => {
                // 转换基于纯文本表示；与 PlainText 同样要求文本类条目。
                Some(plain_text_for_copy(&item).map(|text| transform.apply(&text)))
            }
            _ => None,
        };
        let plain_text = plain_text.transpose()?;
        let path_text = (mode == CopyMode::Paths)
            .then(|| item_paths_for_action(&item).map(|paths| paths.join("\n")))
            .transpose()?;
        let is_rich = mode == CopyMode::Original && item.kind().is_some_and(|kind| kind.is_rich());
        let files = if mode == CopyMode::Files {
            if item.content_type != "image" {
                bail!("该记录不是图片，无法作为文件复制");
            }
            let path = item.image_path.as_deref().context("图片文件路径缺失")?;
            if !Path::new(path).is_file() {
                bail!("图片文件已丢失，无法复制");
            }
            Some(vec![path.to_owned()])
        } else if mode == CopyMode::Original && item.content_type == "files" {
            let paths = History::file_paths_for_copy(&item)?;
            if paths.iter().any(|path| !Path::new(path).exists()) {
                bail!("源文件或文件夹已不存在，无法复制");
            }
            Some(paths)
        } else {
            None
        };
        let image = if mode == CopyMode::Original && item.content_type == "image" {
            let path = item.image_path.as_deref().context("图片文件路径缺失")?;
            if !Path::new(path).is_file() {
                bail!("图片文件已丢失，无法复制");
            }
            Some(std::fs::read(path).map_err(|error| anyhow!("读取图片文件失败：{error}"))?)
        } else {
            None
        };
        let extra_result = if matches!(mode, CopyMode::Original | CopyMode::Html) {
            self.history.native_formats_for_copy(id)
        } else {
            Ok(Vec::new())
        };
        let native = extra_result.as_deref().unwrap_or_default();
        let html = if is_rich || mode == CopyMode::Html {
            item.html_content
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|body| {
                    cf_html_for_write(
                        body,
                        native
                            .iter()
                            .filter(|(name, _)| name.eq_ignore_ascii_case(HTML_FORMAT))
                            .map(|(_, data)| data.as_slice()),
                    )
                })
        } else {
            None
        };
        if mode == CopyMode::Html && html.is_none() {
            bail!("该记录没有 HTML 格式内容");
        }
        // 显式 HTML 只取原生头和选区，不发布其他格式。
        let extras = if mode == CopyMode::Original {
            native
        } else {
            &[]
        };
        // 快照只在此次写回及成功事件均完成后才绑定到请求。
        let stash = (purpose.request_id().is_some() && mode.is_default_paste())
            .then(|| self.snapshot_clipboard_for_paste())
            .flatten();
        let mut state = lock_capture_state(&self.state)?;
        let mut warning;
        // A setter can fail after clearing or writing one image format. Record
        // its sequence before propagating errors to suppress partial self-capture.
        let clipboard_sequence = if let Some(files) = files {
            warning = write_with_extras(extras, &mut state.ignored_sequence, || {
                clipboard_win::raw::set_file_list_with(&files, clipboard_win::options::NoClear)
                    .map_err(|error| anyhow!("复制文件失败：{error}"))
            })?;
            verified_copy_sequence(
                || unsafe { GetClipboardSequenceNumber() },
                || crate::service::file_list::read_files().ok().as_ref() == Some(&files),
            )?
        } else if let Some(png) = image {
            warning = write_image_with_file(
                &item,
                &self.data_dir,
                &png,
                extras,
                &mut state.ignored_sequence,
            )?;
            verified_copy_sequence(
                || unsafe { GetClipboardSequenceNumber() },
                || {
                    self.clipboard
                        .get_buffer("PNG")
                        .ok()
                        .is_some_and(|actual| actual == png)
                },
            )?
        } else if is_rich || mode == CopyMode::Html {
            let text = item
                .text_content
                .as_deref()
                .filter(|s| is_rich && !s.is_empty());
            let rtf = item
                .rtf_content
                .as_deref()
                .filter(|_| is_rich)
                .and_then(clipboard_core::rich::decode_rtf_for_clipboard);
            let html = html.as_deref();
            warning = write_rich_clipboard(
                text,
                html,
                rtf.as_deref(),
                extras,
                &mut state.ignored_sequence,
            )?;
            let sequence = verified_copy_sequence(
                || unsafe { GetClipboardSequenceNumber() },
                || rich_clipboard_matches(&self.clipboard, text, html, rtf.as_deref()),
            )?;
            if html.is_none() && rtf.is_none() {
                warning = Some("富文本格式未写回，已按纯文本复制".into());
            }
            sequence
        } else if mode == CopyMode::Rtf {
            let rtf = rtf_for_copy(item.rtf_content.as_deref())?;
            warning = write_with_extras(extras, &mut state.ignored_sequence, || {
                write_rtf_locked(rtf.as_bytes())
            })?;
            verified_copy_sequence(
                || unsafe { GetClipboardSequenceNumber() },
                || rtf_clipboard_matches(&self.clipboard, rtf.as_bytes()),
            )?
        } else {
            let text = plain_text
                .or(path_text)
                .or(item.text_content)
                .context("记录没有可复制的文本")?;
            warning = write_with_extras(extras, &mut state.ignored_sequence, || {
                clipboard_win::raw::set_string_with(&text, clipboard_win::options::NoClear)
                    .map_err(|error| anyhow!("复制文本失败：{error}"))
            })?;
            verified_copy_sequence(
                || unsafe { GetClipboardSequenceNumber() },
                || self.clipboard.get_text().is_ok_and(|actual| actual == text),
            )?
        };
        // 确认结果必须仍是 setter 记录的写后序列；外部复制即使内容相同也不接管其序列。
        if clipboard_sequence != state.ignored_sequence
            || unsafe { GetClipboardSequenceNumber() } != clipboard_sequence
        {
            bail!("复制过程中剪贴板已被其他应用修改，请重试");
        }
        drop(state);
        if let Err(error) = extra_result {
            warning.get_or_insert_with(|| format!("部分原生格式未写回：{error}"));
        }
        self.send_event(Event::Copied {
            id,
            purpose,
            clipboard_sequence,
            warning,
        })?;
        self.remember_paste_stash(purpose.request_id(), clipboard_sequence, stash);
        Ok(())
    }
}

fn write_merged_clipboard(
    clipboard: &ClipboardContext,
    merged: &clipboard_core::MergedContent,
    ignored_sequence: &mut u32,
) -> Result<u32> {
    let mut contents = Vec::with_capacity(2);
    if !merged.files.is_empty() {
        contents.push(ClipboardContent::Files(merged.files.clone()));
    }
    contents.push(ClipboardContent::Text(merged.text.clone()));
    let write_result = clipboard
        .set(contents)
        .map_err(|error| anyhow!("写入合并内容失败：{error}"));
    *ignored_sequence = unsafe { GetClipboardSequenceNumber() };
    write_result?;
    if *ignored_sequence == 0 {
        bail!("无法确认合并内容的剪贴板序列号，请重试");
    }

    for _ in 0..4 {
        let before = unsafe { GetClipboardSequenceNumber() };
        let text_matches = clipboard
            .get_text()
            .ok()
            .is_some_and(|actual| actual == merged.text);
        let files_match = merged.files.is_empty()
            || crate::service::file_list::read_files()
                .ok()
                .is_some_and(|actual| actual.as_slice() == merged.files.as_slice());
        if !text_matches || !files_match {
            bail!("合并内容写回后格式校验失败，请重试");
        }
        let after = unsafe { GetClipboardSequenceNumber() };
        if before == after {
            *ignored_sequence = after;
            return Ok(after);
        }
        thread::yield_now();
    }
    bail!("合并内容写回后剪贴板持续变化，请重试")
}
