//! Values generated on each use: `{{$guid}}`, `{{$timestamp}}`, `{{$randomEmail}}`…
//!
//! The names are the ones Bruno and Postman use, so collections that use them keep working.

const FIRST: &[&str] = &[
    "Ana", "Marc", "Laura", "Pau", "Lucía", "Jordi", "Elena", "Hugo", "Sara", "David", "Marta",
    "Leo", "Julia", "Iker", "Noa", "Oscar", "Emma", "Liam", "Olivia", "Noah",
];
const LAST: &[&str] = &[
    "García", "Martí", "López", "Puig", "Sánchez", "Vidal", "Romero", "Ferrer", "Navarro", "Soler",
    "Smith", "Johnson", "Brown", "Taylor", "Wilson",
];
const WORDS: &[&str] = &[
    "lorem",
    "ipsum",
    "dolor",
    "sit",
    "amet",
    "consectetur",
    "adipiscing",
    "elit",
    "sed",
    "do",
    "eiusmod",
    "tempor",
    "incididunt",
    "ut",
    "labore",
    "et",
    "dolore",
    "magna",
    "aliqua",
    "enim",
];
const CITIES: &[&str] = &[
    "Barcelona",
    "Madrid",
    "Valencia",
    "Girona",
    "Sevilla",
    "Bilbao",
    "Lisbon",
    "Paris",
    "Berlin",
    "London",
    "Rome",
    "Amsterdam",
];
const COUNTRIES: &[(&str, &str)] = &[
    ("Spain", "ES"),
    ("Portugal", "PT"),
    ("France", "FR"),
    ("Germany", "DE"),
    ("Italy", "IT"),
    ("United Kingdom", "GB"),
    ("Netherlands", "NL"),
    ("United States", "US"),
];
const COLORS: &[&str] = &[
    "red", "green", "blue", "amber", "purple", "orange", "teal", "pink", "black", "white",
];
const COMPANIES: &[&str] = &[
    "Acme", "Globex", "Initech", "Umbrella", "Hooli", "Stark", "Wayne",
];
const JOBS: &[&str] = &[
    "Engineer",
    "Designer",
    "Manager",
    "Analyst",
    "Developer",
    "Consultant",
];
const STREETS: &[&str] = &[
    "Main St",
    "Gran Via",
    "Carrer Major",
    "Rue de la Paix",
    "High Street",
];
const CURRENCIES: &[&str] = &["EUR", "USD", "GBP", "JPY", "CHF"];
const DOMAINS: &[&str] = &["example.com", "example.org", "example.net", "test.dev"];
const EXTENSIONS: &[&str] = &["txt", "json", "png", "pdf", "csv"];

fn pick<'a>(list: &[&'a str]) -> &'a str {
    list[rand::random_range(0..list.len())]
}

fn int(low: u64, high: u64) -> u64 {
    rand::random_range(low..=high)
}

fn alnum(len: usize) -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    (0..len)
        .map(|_| CHARS[rand::random_range(0..CHARS.len())] as char)
        .collect()
}

fn hex(len: usize) -> String {
    (0..len)
        .map(|_| char::from_digit(rand::random_range(0..16u32), 16).unwrap_or('0'))
        .collect()
}

fn words(n: usize) -> String {
    (0..n).map(|_| pick(WORDS)).collect::<Vec<_>>().join(" ")
}

fn sentence() -> String {
    let mut s = words(int(6, 12) as usize);
    if let Some(first) = s.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    s.push('.');
    s
}

fn now() -> jiff::Timestamp {
    jiff::Timestamp::now()
}

fn days_from_now(days: i64) -> String {
    let span = jiff::SignedDuration::from_hours(days * 24);
    now()
        .checked_add(span)
        .unwrap_or_else(|_| now())
        .to_string()
}

/// The value of a dynamic variable (the name without `$`), or `None` if it doesn't exist.
pub fn value(name: &str) -> Option<String> {
    let first = || pick(FIRST).to_owned();
    let last = || pick(LAST).to_owned();
    let v = match name {
        "guid" | "randomUUID" | "uuid" => uuid::Uuid::new_v4().to_string(),
        "timestamp" => now().as_second().to_string(),
        "isoTimestamp" => now().to_string(),
        "randomInt" => int(0, 1000).to_string(),
        "randomBoolean" => (rand::random::<bool>()).to_string(),
        "randomAlphaNumeric" => alnum(1),
        "randomHexColor" => format!("#{}", hex(6)),
        "randomColor" => pick(COLORS).to_owned(),
        "randomFirstName" => first(),
        "randomLastName" => last(),
        "randomFullName" => format!("{} {}", first(), last()),
        "randomNamePrefix" => pick(&["Mr.", "Ms.", "Dr.", "Mx."]).to_owned(),
        "randomUserName" => format!("{}{}", first().to_lowercase(), int(1, 999)),
        "randomEmail" | "randomExampleEmail" => format!(
            "{}.{}@{}",
            ascii(&first()).to_lowercase(),
            ascii(&last()).to_lowercase(),
            pick(DOMAINS)
        ),
        "randomPassword" => alnum(15),
        "randomPhoneNumber" => format!("{}-{}-{}", int(200, 999), int(100, 999), int(1000, 9999)),
        "randomCity" => pick(CITIES).to_owned(),
        "randomStreetAddress" => format!("{} {}", int(1, 300), pick(STREETS)),
        "randomCountry" => COUNTRIES[rand::random_range(0..COUNTRIES.len())]
            .0
            .to_owned(),
        "randomCountryCode" => COUNTRIES[rand::random_range(0..COUNTRIES.len())]
            .1
            .to_owned(),
        "randomLatitude" => format!("{:.6}", rand::random_range(-90.0..90.0)),
        "randomLongitude" => format!("{:.6}", rand::random_range(-180.0..180.0)),
        "randomIP" | "randomIPV4" => {
            format!(
                "{}.{}.{}.{}",
                int(1, 254),
                int(0, 255),
                int(0, 255),
                int(1, 254)
            )
        }
        "randomIPV6" => (0..8).map(|_| hex(4)).collect::<Vec<_>>().join(":"),
        "randomMACAddress" => (0..6).map(|_| hex(2)).collect::<Vec<_>>().join(":"),
        "randomDomainName" => format!("{}.{}", pick(WORDS), pick(&["com", "org", "net", "dev"])),
        "randomUrl" => format!("https://{}.{}", pick(WORDS), pick(&["com", "org", "net"])),
        "randomCompanyName" => format!(
            "{} {}",
            pick(COMPANIES),
            pick(&["Inc", "Ltd", "SL", "GmbH"])
        ),
        "randomJobTitle" => pick(JOBS).to_owned(),
        "randomCurrencyCode" => pick(CURRENCIES).to_owned(),
        "randomPrice" => format!("{}.{:02}", int(1, 999), int(0, 99)),
        "randomWord" => pick(WORDS).to_owned(),
        "randomWords" => words(int(2, 5) as usize),
        "randomLoremWord" => pick(WORDS).to_owned(),
        "randomLoremWords" => words(3),
        "randomLoremSentence" => sentence(),
        "randomLoremParagraph" => (0..3).map(|_| sentence()).collect::<Vec<_>>().join(" "),
        "randomFileName" => format!("{}.{}", pick(WORDS), pick(EXTENSIONS)),
        "randomFileExt" => pick(EXTENSIONS).to_owned(),
        "randomDateFuture" => days_from_now(int(1, 365) as i64),
        "randomDatePast" => days_from_now(-(int(1, 365) as i64)),
        "randomDateRecent" => days_from_now(-(int(0, 2) as i64)),
        "randomBankAccount" => format!("{:08}", int(0, 99_999_999)),
        "randomLocale" => pick(&["es", "ca", "en", "fr", "de", "pt"]).to_owned(),
        _ => return None,
    };
    Some(v)
}

/// The name without accents, for e-mail addresses.
fn ascii(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' => 'a',
            'é' | 'è' => 'e',
            'í' | 'ï' => 'i',
            'ó' | 'ò' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// The names offered by the autocompletion.
pub const NAMES: &[&str] = &[
    "$guid",
    "$timestamp",
    "$isoTimestamp",
    "$randomUUID",
    "$randomInt",
    "$randomBoolean",
    "$randomFirstName",
    "$randomLastName",
    "$randomFullName",
    "$randomEmail",
    "$randomUserName",
    "$randomPassword",
    "$randomPhoneNumber",
    "$randomCity",
    "$randomCountry",
    "$randomIP",
    "$randomUrl",
    "$randomWord",
    "$randomLoremSentence",
    "$randomDateFuture",
    "$randomDatePast",
    "$randomPrice",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offered_name_exists() {
        for name in NAMES {
            assert!(value(&name[1..]).is_some(), "{name}");
        }
        assert!(value("nope").is_none());
        assert!(value("randomEmail").unwrap().contains('@'));
    }
}
