//! Greets the user the way Seneca greeted his friend Lucilius in his letters, and says goodbye like
//! he did.

use gtk::glib;

/// How every letter ends: "farewell".
pub const FAREWELL: &str = "Vale";
/// Names of accounts that say nothing about the person.
const SHARED_LOGINS: [&str; 4] = ["user", "admin", "root", "guest"];

/// The first line of a letter to the user.
#[derive(Debug, PartialEq, Eq)]
pub struct Greeting {
    pub latin: String,
    pub meaning: String,
}

impl Greeting {
    /// Uses the name from the user's account.
    pub fn for_user() -> Self {
        let full_name = glib::real_name().to_string_lossy().into_owned();
        let login = glib::user_name().to_string_lossy().into_owned();
        Self::for_name(&first_name(&full_name, &login))
    }

    fn for_name(name: &str) -> Self {
        // Latin says "to Fabius" as "Fabio", and "to Anna" as "Annae".
        let (receiver, is_masculine) = if let Some(stem) = name.strip_suffix("us") {
            (format!("{stem}o"), true)
        } else if name.ends_with('a') {
            (format!("{name}e"), false)
        } else {
            (name.to_owned(), name.ends_with('o'))
        };
        // "Suo" means "his", but only fits a masculine word.
        let (suo, his) = if is_masculine {
            (" suo", " his")
        } else {
            ("", "")
        };
        Self {
            latin: format!("Seneca {receiver}{suo} salutem"),
            meaning: format!("Seneca greets{his} {name}."),
        }
    }
}

/// The first name from the account, or else the login name. Without either, it is Lucilius, to whom
/// Seneca wrote.
fn first_name(full_name: &str, login: &str) -> String {
    // GLib calls somebody without a full name "Unknown".
    let full_name = if full_name == "Unknown" {
        ""
    } else {
        full_name
    };
    let login = (!SHARED_LOGINS.contains(&login)).then_some(login);
    let name = full_name
        .split_whitespace()
        .chain(login)
        .find(|word| is_name(word))
        .unwrap_or("Lucilius");
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// Leaves out titles such as "Dr.", initials, and logins with digits.
fn is_name(word: &str) -> bool {
    word.chars().count() >= 2
        && word.starts_with(char::is_alphabetic)
        && word
            .chars()
            .all(|letter| letter.is_alphabetic() || matches!(letter, '-' | '\'' | '’'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case("Fabio", "Seneca Fabio suo salutem", "Seneca greets his Fabio.")]
    #[case("Marcus", "Seneca Marco suo salutem", "Seneca greets his Marcus.")]
    #[case("Anna", "Seneca Annae salutem", "Seneca greets Anna.")]
    #[case(
        "Lucilius",
        "Seneca Lucilio suo salutem",
        "Seneca greets his Lucilius."
    )]
    #[case("Ingrid", "Seneca Ingrid salutem", "Seneca greets Ingrid.")]
    fn greets_in_latin(#[case] name: &str, #[case] latin: &str, #[case] meaning: &str) {
        let greeting = Greeting::for_name(name);
        assert_eq!(
            (greeting.latin.as_str(), greeting.meaning.as_str()),
            (latin, meaning)
        );
    }

    #[rstest]
    #[case("Anna Example", "anna", "Anna")]
    #[case("Unknown", "fabio", "Fabio")]
    #[case("", "fabio", "Fabio")]
    #[case("Dr. Anna Example", "anna", "Anna")]
    #[case("J. Anna", "anna", "Anna")]
    #[case("Anne-Marie Example", "am", "Anne-Marie")]
    #[case("", "fabio42", "Lucilius")]
    #[case("Unknown", "user", "Lucilius")]
    #[case("", "", "Lucilius")]
    fn finds_the_first_name(#[case] full: &str, #[case] login: &str, #[case] name: &str) {
        assert_eq!(first_name(full, login), name);
    }
}
