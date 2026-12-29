//! Greets the user the way Seneca greeted his friend Lucilius, and says goodbye like he did.

use gtk::glib;

/// How every letter ends: "farewell".
pub const FAREWELL: &str = "Vale";

/// The first line of a letter from Lucilius to the user.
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
        let (suo, his) = if is_masculine { (" suo", " his") } else { ("", "") };
        Self {
            latin: format!("Lucilius {receiver}{suo} salutem"),
            meaning: format!("Lucilius greets{his} {name}."),
        }
    }
}

/// Falls back to the login name, because not every account has a full name.
fn first_name(full_name: &str, login: &str) -> String {
    // GLib calls somebody without a full name "Unknown".
    let full_name = if full_name == "Unknown" { "" } else { full_name };
    let name = full_name.split_whitespace().next().unwrap_or(login);
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case("Fabio", "Lucilius Fabio suo salutem", "Lucilius greets his Fabio.")]
    #[case("Marcus", "Lucilius Marco suo salutem", "Lucilius greets his Marcus.")]
    #[case("Anna", "Lucilius Annae salutem", "Lucilius greets Anna.")]
    #[case("Ingrid", "Lucilius Ingrid salutem", "Lucilius greets Ingrid.")]
    fn greets_in_latin(#[case] name: &str, #[case] latin: &str, #[case] meaning: &str) {
        let greeting = Greeting::for_name(name);
        assert_eq!((greeting.latin.as_str(), greeting.meaning.as_str()), (latin, meaning));
    }

    #[rstest]
    #[case("Anna Example", "anna", "Anna")]
    #[case("Unknown", "fabio", "Fabio")]
    #[case("", "fabio", "Fabio")]
    fn finds_the_first_name(#[case] full: &str, #[case] login: &str, #[case] name: &str) {
        assert_eq!(first_name(full, login), name);
    }
}
