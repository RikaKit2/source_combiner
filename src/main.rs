use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, Error, ErrorKind, Write};
use std::path::{Path, PathBuf};

enum InputMode {
  Cli,
  Interactive,
}

enum CliAction {
  Help,
  Run(CombineConfig),
}

enum EntryKind {
  Directory,
  File,
  Other,
}

enum WildcardPattern<'a> {
  Any,
  Contains(&'a str),
  Prefix(&'a str),
  Suffix(&'a str),
  Substring(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CombineConfig {
  project_root: PathBuf,
  output_file: PathBuf,
  extensions: Vec<String>,
  excludes: Vec<String>,
}

impl InputMode {
  fn from_args(args: &[String]) -> Self {
    match args.len() > 1 {
      true => Self::Cli,
      false => Self::Interactive,
    }
  }
}

impl EntryKind {
  fn from_path(path: &Path) -> Self {
    match (path.is_dir(), path.is_file()) {
      (true, _) => Self::Directory,
      (false, true) => Self::File,
      (false, false) => Self::Other,
    }
  }
}

impl<'a> WildcardPattern<'a> {
  fn parse(pattern: &'a str) -> Self {
    match pattern {
      "*" => Self::Any,
      _ => match pattern.strip_suffix('*') {
        Some(prefix) => match prefix.strip_prefix('*') {
          Some(inner) => Self::Contains(inner),
          None => Self::Prefix(prefix),
        },
        None => match pattern.strip_prefix('*') {
          Some(suffix) => Self::Suffix(suffix),
          None => Self::Substring(pattern),
        },
      },
    }
  }

  fn matches(&self, text: &str) -> bool {
    match self {
      Self::Any => true,
      Self::Contains(inner) => text.contains(inner),
      Self::Prefix(prefix) => text.starts_with(prefix),
      Self::Suffix(suffix) => text.ends_with(suffix),
      Self::Substring(pat) => text == *pat || text.contains(pat),
    }
  }
}

fn main() -> io::Result<()> {
  let args: Vec<String> = env::args().collect();
  match resolve_action(&args)? {
    CliAction::Help => {
      print_help();
      Ok(())
    }
    CliAction::Run(config) => run_combine(&config),
  }
}

fn resolve_action(args: &[String]) -> io::Result<CliAction> {
  match InputMode::from_args(args) {
    InputMode::Cli => parse_cli_args(args),
    InputMode::Interactive => {
      let stdin = io::stdin();
      let mut reader = stdin.lock();
      let config = parse_interactive_args(&mut reader)?;
      Ok(CliAction::Run(config))
    }
  }
}

fn run_combine(config: &CombineConfig) -> io::Result<()> {
  validate_project_root(&config.project_root, true)?;
  ensure_output_parent(&config.output_file)?;

  let mut file = File::create(&config.output_file)?;
  print_run_summary(config);

  let mut matched_files = Vec::new();
  collect_files(
    &config.project_root,
    &config.project_root,
    &config.extensions,
    &config.excludes,
    &mut matched_files,
  )?;
  matched_files.sort();

  println!("Found {} files to combine.", matched_files.len());
  for path in &matched_files {
    write_file_content(&config.project_root, path, &mut file)?;
  }

  println!("End. Successfully written to {}", config.output_file.display());
  Ok(())
}

fn validate_project_root(project_root: &Path, include_path_in_error: bool) -> io::Result<()> {
  match project_root.exists() && project_root.is_dir() {
    true => Ok(()),
    false => {
      let message = match include_path_in_error {
        true => format!("Project root directory not found: {}", project_root.display()),
        false => "Project root directory not found".to_string(),
      };
      Err(Error::new(ErrorKind::NotFound, message))
    }
  }
}

fn ensure_output_parent(output_file: &Path) -> io::Result<()> {
  match output_file.parent() {
    Some(parent) => match parent.as_os_str().is_empty() {
      true => Ok(()),
      false => fs::create_dir_all(parent),
    },
    None => Ok(()),
  }
}

fn print_run_summary(config: &CombineConfig) {
  println!("Processing directory: {}", config.project_root.display());
  println!("Output file: {}", config.output_file.display());
  match config.extensions.is_empty() {
    false => println!("Target extensions: {:?}", config.extensions),
    true => println!("Target extensions: all matching files"),
  }
  match config.excludes.is_empty() {
    false => println!("Excludes: {:?}", config.excludes),
    true => {}
  }
}

#[derive(Default)]
struct CliBuilder {
  input_path: Option<PathBuf>,
  output_path: Option<PathBuf>,
  extensions: Vec<String>,
  excludes: Vec<String>,
  positional: Vec<String>,
}

impl CliBuilder {
  fn apply_positional(&mut self) {
    let mut rest = self.positional.drain(..);
    match self.input_path.is_none() {
      true => self.input_path = rest.next().map(PathBuf::from),
      false => {}
    }
    match self.output_path.is_none() {
      true => self.output_path = rest.next().map(|val| resolve_output_path(&val)),
      false => {}
    }
    match self.extensions.is_empty() {
      true => match rest.next() {
        Some(val) => self.extensions.extend(split_comma_list(&val)),
        None => {}
      },
      false => {}
    }
    match self.excludes.is_empty() {
      true => match rest.next() {
        Some(val) => self.excludes.extend(split_comma_list(&val)),
        None => {}
      },
      false => {}
    }
  }

  fn build(mut self) -> io::Result<CombineConfig> {
    self.apply_positional();
    let project_root = self.input_path.ok_or_else(|| {
      Error::new(
        ErrorKind::InvalidInput,
        "Missing input path. Usage: source_combiner <input_dir> <output_file> [exts] [excludes]",
      )
    })?;
    let output_file = self.output_path.unwrap_or_else(|| PathBuf::from("combined.txt"));
    Ok(CombineConfig {
      project_root,
      output_file,
      extensions: self.extensions,
      excludes: self.excludes,
    })
  }
}

fn parse_cli_args(args: &[String]) -> io::Result<CliAction> {
  let mut builder = CliBuilder::default();
  let mut index = 1;

  while index < args.len() {
    match args[index].as_str() {
      "-h" | "--help" => return Ok(CliAction::Help),
      "-i" | "--input" => {
        index += 1;
        match args.get(index) {
          Some(val) => builder.input_path = Some(PathBuf::from(val)),
          None => {}
        }
      }
      "-o" | "--output" => {
        index += 1;
        match args.get(index) {
          Some(val) => builder.output_path = Some(resolve_output_path(val)),
          None => {}
        }
      }
      "-e" | "--ext" | "--extensions" => {
        index += 1;
        match args.get(index) {
          Some(val) => builder.extensions.extend(split_comma_list(val)),
          None => {}
        }
      }
      "-x" | "--exclude" => {
        index += 1;
        match args.get(index) {
          Some(val) => builder.excludes.extend(split_comma_list(val)),
          None => {}
        }
      }
      other => match other.starts_with('-') {
        false => builder.positional.push(other.to_string()),
        true => {}
      },
    }
    index += 1;
  }

  Ok(CliAction::Run(builder.build()?))
}

fn read_prompt_line<R: BufRead>(reader: &mut R, prompt: &str) -> io::Result<String> {
  println!("{}", prompt);
  let mut input = String::new();
  reader.read_line(&mut input)?;
  Ok(input.trim().to_string())
}

fn parse_interactive_args<R: BufRead>(reader: &mut R) -> io::Result<CombineConfig> {
  let root_input = read_prompt_line(reader, "Please input path to scan:")?;
  let project_root = PathBuf::from(root_input);
  validate_project_root(&project_root, false)?;

  let extension_input = read_prompt_line(
    reader,
    "Please input file extensions to combine (comma-separated, e.g. rs,c,h or * for all):",
  )?;
  let extensions = split_comma_list(&extension_input);

  let out_input = read_prompt_line(reader, "Please input path to out file (file path or directory):")?;
  let output_file = resolve_output_path(&out_input);

  let exclude_input = read_prompt_line(
    reader,
    "Please input exclude patterns (comma-separated, optional, e.g. chunk-*,jquery*):",
  )?;
  let excludes = split_comma_list(&exclude_input);

  Ok(CombineConfig {
    project_root,
    output_file,
    extensions,
    excludes,
  })
}

fn resolve_output_path(input_str: &str) -> PathBuf {
  let trimmed = input_str.trim();
  let path = PathBuf::from(trimmed);
  let is_explicit_file =
    trimmed.ends_with(".txt") || trimmed.ends_with(".md") || (!trimmed.ends_with('/') && path.extension().is_some() && !path.is_dir());

  match is_explicit_file {
    true => path,
    false => path.join("combined.txt"),
  }
}

fn split_comma_list(input: &str) -> Vec<String> {
  input
    .split(',')
    .map(|item| item.trim().trim_start_matches('.').to_string())
    .filter(|item| !item.is_empty())
    .collect()
}

fn collect_files(
  project_root: &Path, current_dir: &Path, extensions: &[String], excludes: &[String], collected: &mut Vec<PathBuf>,
) -> io::Result<()> {
  for entry in fs::read_dir(current_dir)? {
    let entry = entry?;
    let path = entry.path();
    let rel_path = path.strip_prefix(project_root).unwrap_or(&path);
    let rel_str = rel_path.to_string_lossy();
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");

    match matches_exclude(&rel_str, file_name, excludes) {
      true => continue,
      false => {}
    }

    match EntryKind::from_path(&path) {
      EntryKind::Directory => collect_files(project_root, &path, extensions, excludes, collected)?,
      EntryKind::File => match matches_extension(&path, extensions) {
        true => collected.push(path),
        false => {}
      },
      EntryKind::Other => {}
    }
  }
  Ok(())
}

fn matches_extension(path: &Path, extensions: &[String]) -> bool {
  let include_all = extensions.is_empty() || extensions.iter().any(|e| e == "*" || e.eq_ignore_ascii_case("all"));
  match include_all {
    true => true,
    false => {
      let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
      extensions.iter().any(|ext| matches_single_extension(path, file_name, ext))
    }
  }
}

fn matches_single_extension(path: &Path, file_name: &str, ext: &str) -> bool {
  match ext.contains('.') {
    true => file_name.ends_with(&format!(".{}", ext)),
    false => match path.extension().and_then(|e| e.to_str()) {
      Some(file_ext) => file_ext.eq_ignore_ascii_case(ext),
      None => false,
    },
  }
}

fn matches_exclude(rel_path_str: &str, file_name: &str, excludes: &[String]) -> bool {
  excludes.iter().any(|raw_pat| {
    let pat = raw_pat.trim();
    match pat.is_empty() {
      true => false,
      false => {
        let wildcard = WildcardPattern::parse(pat);
        wildcard.matches(file_name) || wildcard.matches(rel_path_str)
      }
    }
  })
}

fn write_file_content(project_root: &Path, path: &Path, file: &mut File) -> io::Result<()> {
  println!("Writing file: {}", path.display());

  let relative_path = path.strip_prefix(project_root).unwrap_or(path);
  let content = match fs::read_to_string(path) {
    Ok(text) => text,
    Err(err) => {
      eprintln!("Warning: skipping unreadable / non-UTF8 file {}: {}", path.display(), err);
      return Ok(());
    }
  };

  let cleaned_content = clean_content(&content);
  let header = format!("/* FILE: {} */", relative_path.display());
  let separator = format!("/* {} */", "=".repeat(header.len().saturating_sub(4)));

  writeln!(file, "{}", header)?;
  writeln!(file, "{}", separator)?;
  writeln!(file, "{}", cleaned_content)?;
  writeln!(file)?;

  Ok(())
}

fn clean_content(content: &str) -> String {
  content
    .lines()
    .filter(|line| !line.trim().is_empty() && !line.trim().starts_with("/*"))
    .collect::<Vec<&str>>()
    .join("\n")
}

fn print_help() {
  println!("source_combiner - Combine source code files into a single annotated file");
  println!();
  println!("Usage:");
  println!("  source_combiner <input_dir> <output_file> [extensions] [excludes]");
  println!("  source_combiner -i <input_dir> -o <output_file> [-e <extensions>] [-x <excludes>]");
  println!("  source_combiner (without arguments for interactive mode)");
  println!();
  println!("Options:");
  println!("  -i, --input <PATH>        Directory to scan");
  println!("  -o, --output <PATH>       Output file or directory");
  println!("  -e, --ext <EXTS>          Comma-separated extensions (e.g. js,ts,html or * for all)");
  println!("  -x, --exclude <PATTERNS>  Comma-separated exclude patterns (e.g. chunk-*,jquery*,*.min.js)");
  println!("  -h, --help                Show this help message");
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::io::Cursor;
  use std::time::{SystemTime, UNIX_EPOCH};

  fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).expect("system time").as_nanos();
    let dir = env::temp_dir().join(format!("source_combiner_test_{}_{}", label, nanos));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
  }

  #[test]
  fn cli_parses_positional_and_flags() {
    let positional = vec![
      "source_combiner".to_string(),
      "./src".to_string(),
      "./out.md".to_string(),
      "rs,toml".to_string(),
      "target,*.bak".to_string(),
    ];
    match parse_cli_args(&positional).expect("parse positional") {
      CliAction::Run(cfg) => {
        assert_eq!(cfg.project_root, PathBuf::from("./src"));
        assert_eq!(cfg.output_file, PathBuf::from("./out.md"));
        assert_eq!(cfg.extensions, vec!["rs", "toml"]);
        assert_eq!(cfg.excludes, vec!["target", "*.bak"]);
      }
      CliAction::Help => panic!("expected Run"),
    }

    let flagged = vec![
      "source_combiner".to_string(),
      "-i".to_string(),
      "./proj".to_string(),
      "-o".to_string(),
      "./out_dir/".to_string(),
      "-e".to_string(),
      ".rs,.md".to_string(),
      "-x".to_string(),
      "chunk-*".to_string(),
    ];
    match parse_cli_args(&flagged).expect("parse flagged") {
      CliAction::Run(cfg) => {
        assert_eq!(cfg.project_root, PathBuf::from("./proj"));
        assert_eq!(cfg.output_file, PathBuf::from("./out_dir/combined.txt"));
        assert_eq!(cfg.extensions, vec!["rs", "md"]);
        assert_eq!(cfg.excludes, vec!["chunk-*"]);
      }
      CliAction::Help => panic!("expected Run"),
    }
  }

  #[test]
  fn cli_help_and_missing_input() {
    let help = vec!["source_combiner".to_string(), "--help".to_string()];
    match parse_cli_args(&help).expect("parse help") {
      CliAction::Help => {}
      CliAction::Run(_) => panic!("expected Help"),
    }

    let missing = vec!["source_combiner".to_string(), "-o".to_string(), "out.txt".to_string()];
    assert!(parse_cli_args(&missing).is_err());
  }

  #[test]
  fn interactive_mode_reads_config() {
    let root = make_temp_dir("interactive");
    let input = format!("{}\nrs, toml\n{}/bundle.md\ntarget/*, *.log\n", root.display(), root.display());
    let mut cursor = Cursor::new(input.as_bytes());
    let cfg = parse_interactive_args(&mut cursor).expect("interactive config");

    assert_eq!(cfg.project_root, root);
    assert_eq!(cfg.output_file, root.join("bundle.md"));
    assert_eq!(cfg.extensions, vec!["rs", "toml"]);
    assert_eq!(cfg.excludes, vec!["target/*", "*.log"]);

    fs::remove_dir_all(&root).ok();
  }

  #[test]
  fn wildcard_and_extension_matching_work() {
    assert!(WildcardPattern::parse("*").matches("anything"));
    assert!(WildcardPattern::parse("chunk-*").matches("chunk-123.js"));
    assert!(WildcardPattern::parse("*.min.js").matches("app.min.js"));
    assert!(WildcardPattern::parse("*vendor*").matches("lib/vendor/mod.js"));
    assert!(!WildcardPattern::parse("chunk-*").matches("main.js"));

    let exts = vec!["rs".to_string(), "min.js".to_string()];
    assert!(matches_extension(Path::new("src/main.RS"), &exts));
    assert!(matches_extension(Path::new("web/app.min.js"), &exts));
    assert!(!matches_extension(Path::new("web/app.js"), &exts));
    assert!(matches_extension(Path::new("any.bin"), &["*".to_string()]));
  }

  #[test]
  fn run_combine_writes_cleaned_output_and_skips_excludes() {
    let root = make_temp_dir("combine");
    let src_dir = root.join("src");
    let skip_dir = root.join("node_modules");
    fs::create_dir_all(&src_dir).expect("src dir");
    fs::create_dir_all(&skip_dir).expect("skip dir");

    fs::write(src_dir.join("a.rs"), "/* header */\nfn a() {}\n\nfn b() {}\n").expect("write a.rs");
    fs::write(skip_dir.join("ignored.rs"), "fn ignored() {}\n").expect("write ignored.rs");
    fs::write(src_dir.join("raw.bin"), [0xff, 0xfe, 0x00]).expect("write raw.bin");

    let out_file = root.join("out/result.txt");
    let config = CombineConfig {
      project_root: root.clone(),
      output_file: out_file.clone(),
      extensions: vec!["rs".to_string(), "bin".to_string()],
      excludes: vec!["node_modules".to_string()],
    };

    run_combine(&config).expect("run combine");
    let result = fs::read_to_string(&out_file).expect("read output");
    assert!(result.contains("/* FILE: src/a.rs */"));
    assert!(result.contains("fn a() {}\nfn b() {}"));
    assert!(!result.contains("/* header */"));
    assert!(!result.contains("ignored.rs"));

    fs::remove_dir_all(&root).ok();
  }
}
