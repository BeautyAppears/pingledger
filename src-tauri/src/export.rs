use crate::{CommandError, Sample};
use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};
use tauri::{AppHandle, Window};
use tauri_plugin_dialog::DialogExt;
use tempfile::NamedTempFile;

const SHEET_NAME_LIMIT: usize = 31;
const CELL_TEXT_LIMIT: usize = 32_767;
const FIRST_SAMPLE_ROW: u32 = 4;
const EXCEL_UNIX_EPOCH: f64 = 25_569.0;
const MILLIS_PER_DAY: f64 = 86_400_000.0;

#[derive(Deserialize)]
pub(crate) struct ExportTarget {
    id: String,
    name: String,
    host: String,
    group: String,
}

#[derive(Serialize)]
pub(crate) struct ExportSummary {
    pub(crate) path: String,
    pub(crate) samples: usize,
}

#[tauri::command]
pub(crate) async fn export_xlsx(
    app: AppHandle,
    window: Window,
    targets: Vec<ExportTarget>,
    since: i64,
    run: Option<i64>,
) -> Result<Option<ExportSummary>, CommandError> {
    if targets.is_empty() {
        return Err(CommandError::new("export", "当前没有可导出的目标"));
    }

    // 样本由 Rust 直接按时间窗查库，避免把每个目标的全部样本序列化后过一遍 IPC。
    let database = crate::database_handle(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let run_record = match run {
            Some(id) => Some(database.get_run(id)?.ok_or_else(|| {
                CommandError::new("export", "结果组不存在或已被删除")
            })?),
            None => None,
        };
        let file_name = run_record
            .as_ref()
            .map(|record| clean_sheet_name(&record.name))
            .filter(|name| !name.is_empty())
            .map(|name| format!("{name}.xlsx"))
            .unwrap_or_else(|| "pingledger.xlsx".to_owned());

        let Some(path) = app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("导出 XLSX")
            .set_file_name(&file_name)
            .add_filter("Excel 工作簿", &["xlsx"])
            .blocking_save_file()
        else {
            return Ok(None);
        };

        let path = path
            .into_path()
            .map_err(|error| CommandError::new("export", format!("无法读取保存路径：{error}")))?;
        let samples = write_xlsx(&path, &targets, |id| match run {
            // 记录导出完整样本，不受实时窗口 10,000 条上限影响。
            Some(run) => database.run_samples(id, run),
            None => database.history(id, since),
        })?;
        Ok(Some(ExportSummary {
            path: path.display().to_string(),
            samples,
        }))
    })
    .await
    .map_err(|error| CommandError::new("export", format!("导出任务失败：{error}")))?
}

fn write_xlsx(
    path: &Path,
    targets: &[ExportTarget],
    mut load: impl FnMut(&str) -> Result<Vec<Sample>, CommandError>,
) -> Result<usize, CommandError> {
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xlsx"))
    {
        return Err(CommandError::new(
            "export",
            "请选择扩展名为 .xlsx 的文件",
        ));
    }
    let directory = path.parent().filter(|parent| !parent.as_os_str().is_empty()).ok_or_else(
        || CommandError::new("export", "保存路径缺少目录"),
    )?;
    let mut workbook = Workbook::new();
    let mut used_names = HashSet::from(["history".to_owned(), "历史记录".to_owned()]);
    let header = Format::new().set_bold().set_background_color(0xe8f0fe);
    let date_format = Format::new().set_num_format("yyyy-mm-dd hh:mm:ss.000");
    let mut written = 0;

    for target in targets {
        // 逐个目标查库，峰值内存只与单目标的 10,000 条上限有关。
        let samples = load(&target.id)?;
        let sheet = workbook
            .add_worksheet_with_constant_memory()
            .map_err(|error| save_error(path, error))?;
        sheet
            .set_name(unique_sheet_name(
                &target.name,
                &target.host,
                &mut used_names,
            ))
            .map_err(|error| save_error(path, error))?;
        sheet.set_column_width(0, 28).map_err(|error| save_error(path, error))?;
        sheet.set_column_width(1, 24).map_err(|error| save_error(path, error))?;
        sheet.set_column_width(2, 19).map_err(|error| save_error(path, error))?;
        sheet
            .write_row_with_format(0, 0, ["name", "host", "group"], &header)
            .map_err(|error| save_error(path, error))?;
        sheet
            .write_row(
                1,
                0,
                [&target.name, &target.host, &target.group]
                    .map(|value| truncate_utf16(value, CELL_TEXT_LIMIT)),
            )
            .map_err(|error| save_error(path, error))?;
        sheet
            .write_row_with_format(
                FIRST_SAMPLE_ROW - 1,
                0,
                ["ts (UTC)", "ms", "status"],
                &header,
            )
            .map_err(|error| save_error(path, error))?;
        sheet
            .set_freeze_panes(FIRST_SAMPLE_ROW, 0)
            .map_err(|error| save_error(path, error))?;

        for (index, sample) in samples.iter().enumerate() {
            let row = FIRST_SAMPLE_ROW + index as u32;
            // SQLite 时间戳为 Unix 毫秒，保留毫秒精度并以 UTC 显示。
            let serial = EXCEL_UNIX_EPOCH + sample.ts as f64 / MILLIS_PER_DAY;
            // 单条时间戳越界不应让整份导出失败。
            if let Ok(timestamp) = ExcelDateTime::from_serial_datetime(serial) {
                sheet
                    .write_datetime_with_format(row, 0, &timestamp, &date_format)
                    .map_err(|error| save_error(path, error))?;
            }
            if let Some(ms) = sample.ms {
                sheet.write_number(row, 1, ms).map_err(|error| save_error(path, error))?;
            }
            sheet
                .write_string(row, 2, sample.status.as_str())
                .map_err(|error| save_error(path, error))?;
        }
        written += samples.len();
    }

    // 生成完整工作簿后再替换目标文件，保留失败时的原文件。
    let mut output = NamedTempFile::new_in(directory).map_err(|error| save_error(path, error))?;
    workbook.save_to_writer(output.as_file_mut()).map_err(|error| save_error(path, error))?;
    output.as_file().sync_all().map_err(|error| save_error(path, error))?;
    output
        .persist(path)
        .map_err(|error| save_error(path, error.error))?;
    Ok(written)
}

fn save_error(path: &Path, error: impl std::fmt::Display) -> CommandError {
    CommandError::new(
        "export",
        format!("无法保存至 {}（{error}）", path.display()),
    )
}

fn clean_sheet_name(name: &str) -> String {
    name.trim()
        .chars()
        .map(|ch| {
            if ch.is_control()
                || matches!(
                    ch,
                    '\\' | '/' | '?' | '*' | ':' | '[' | ']' | '\u{fffe}' | '\u{ffff}'
                )
            {
                '_'
            } else {
                ch
            }
        })
        .collect::<String>()
        .trim_matches(|ch: char| ch.is_whitespace() || ch == '\'')
        .to_owned()
}

fn unique_sheet_name(name: &str, host: &str, used: &mut HashSet<String>) -> String {
    let mut base = clean_sheet_name(name);
    if base.is_empty() {
        base = clean_sheet_name(host);
    }
    if base.is_empty() {
        base = "目标".into();
    }

    let base = truncate_utf16(&base, SHEET_NAME_LIMIT)
        .trim_end_matches(|ch: char| ch.is_whitespace() || ch == '\'');
    if used.insert(base.to_lowercase()) {
        return base.to_owned();
    }

    let mut index = 2;
    loop {
        let suffix = format!(" ({index})");
        let prefix = truncate_utf16(base, SHEET_NAME_LIMIT - suffix.len()).trim_end();
        let candidate = format!("{prefix}{suffix}");
        if used.insert(candidate.to_lowercase()) {
            return candidate;
        }
        index += 1;
    }
}

fn truncate_utf16(value: &str, limit: usize) -> &str {
    let mut length = 0;
    for (offset, ch) in value.char_indices() {
        length += ch.len_utf16();
        if length > limit {
            return &value[..offset];
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProbeStatus;

    fn target() -> ExportTarget {
        ExportTarget {
            id: "host-id".to_owned(),
            name: "本机.01".to_owned(),
            host: "127.0.0.1".to_owned(),
            group: "默认".to_owned(),
        }
    }

    fn sample() -> Sample {
        Sample {
            ts: 1_700_000_000_123,
            ms: Some(0.0),
            status: ProbeStatus::Reply,
        }
    }

    fn load_one(_: &str) -> Result<Vec<Sample>, CommandError> {
        Ok(vec![sample()])
    }

    #[test]
    fn retains_periods_and_normalizes_excel_names() {
        let mut used = HashSet::from(["history".to_owned()]);
        assert_eq!(unique_sheet_name("", "1.1.1.1", &mut used), "1.1.1.1");
        assert_eq!(unique_sheet_name("", "::1", &mut used), "__1");
        assert_eq!(
            unique_sheet_name("'Edge/[A]:?'", "host", &mut used),
            "Edge__A___"
        );
        assert_eq!(
            unique_sheet_name("History", "host", &mut used),
            "History (2)"
        );
        assert_eq!(
            unique_sheet_name("edge__a___", "host", &mut used),
            "edge__a___ (2)"
        );
    }

    #[test]
    fn keeps_unique_suffixes_within_excel_length() {
        let mut used = HashSet::new();
        let long = "测试.😀".repeat(20);
        let first = unique_sheet_name(&long, "host", &mut used);
        let second = unique_sheet_name(&long, "host", &mut used);
        assert!(first.encode_utf16().count() <= SHEET_NAME_LIMIT);
        assert!(second.encode_utf16().count() <= SHEET_NAME_LIMIT);
        assert!(second.ends_with(" (2)"));
    }

    #[test]
    fn writes_xlsx_over_an_existing_export() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("探测记录.XLSX");
        std::fs::write(&path, "old").unwrap();

        assert_eq!(write_xlsx(&path, &[target()], load_one).unwrap(), 1);
        assert!(std::fs::read(&path).unwrap().starts_with(b"PK\x03\x04"));
    }

    #[test]
    fn protects_other_files_from_overwrite() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("pingledger.db");
        std::fs::write(&path, "original").unwrap();

        let error = write_xlsx(&path, &[target()], load_one).unwrap_err();
        assert_eq!(error.code, "export");
        assert!(error.message.contains(".xlsx"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
    }

    #[test]
    fn reports_history_failures_before_writing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("pingledger.xlsx");

        let error = write_xlsx(&path, &[target()], |_| {
            Err(CommandError::new("database", "读取样本失败"))
        })
        .unwrap_err();
        assert_eq!(error.code, "database");
        assert!(!path.exists());
    }
}
