use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

fn main() -> io::Result<()> {
  println!("Please input path to scan:");
  let mut user_input = String::new();
  io::stdin().read_line(&mut user_input).expect("Error: unable to read user input");
  let project_root = PathBuf::from(user_input.trim().to_string());

  if !project_root.exists() || !project_root.is_dir() {
    return Err(io::Error::new(io::ErrorKind::NotFound, "Project root directory not found"));
  }

  println!("Please input file extension to combine (e.g., rs, c, h):");
  let mut extension_input = String::new();
  io::stdin().read_line(&mut extension_input).expect("Error: unable to read user input");
  let target_extension = extension_input.trim().to_string();

  println!("Please input path to out file:");
  let mut user_input = String::new();
  io::stdin().read_line(&mut user_input).expect("Error: unable to read user input");
  let output_file = PathBuf::from(user_input.trim().to_string()).join("combined.txt");

  let mut file = fs::File::create(&output_file)?;

  println!("Processing directory: {}", project_root.display());
  process_directory(&project_root, &project_root, &target_extension, &mut file)?;

  println!("End");
  Ok(())
}

fn process_directory(project_root: &PathBuf, current_dir: &PathBuf, extension: &str, file: &mut fs::File) -> io::Result<()> {
  for entry in fs::read_dir(current_dir)? {
    let entry = entry?;
    let path = entry.path();

    if path.is_dir() {
      process_directory(project_root, &path, extension, file)?;
    } else if path.is_file() {
      if let Some(ext) = path.extension() {
        if ext == extension {
          write_file_content(project_root, &path, file)?;
        }
      }
    }
  }
  Ok(())
}

fn write_file_content(project_root: &PathBuf, path: &Path, file: &mut fs::File) -> io::Result<()> {
  println!("Writing file: {}", path.display());
  
  // Calculate relative path from project root
  let relative_path = path.strip_prefix(project_root)
    .unwrap_or(path)
    .to_path_buf();
  
  let content = fs::read_to_string(path)?;
  let cleaned_content = clean_content(&content);
  
  // Add file header with relative path
  let header = format!("/* FILE: {} */", relative_path.display());
  let separator = format!("/* {} */", "=".repeat(header.len() - 4));
  
  writeln!(file, "{}", header)?;
  writeln!(file, "{}", separator)?;
  writeln!(file, "{}", cleaned_content)?;
  writeln!(file)?;

  Ok(())
}

fn clean_content(content: &str) -> String {
  content.lines()
    .filter(|line| !line.trim().is_empty() && !line.trim().starts_with("/*"))
    .collect::<Vec<&str>>()
    .join("\n")
}
