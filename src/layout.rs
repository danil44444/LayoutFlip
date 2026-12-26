// Одинаковые позиции в этих двух строках — одна и та же физическая клавиша.
// Первые четыре ряда без Shift, следующие четыре — с Shift.
const EN: &str = concat!(
    "`1234567890-=",
    "qwertyuiop[]\\",
    "asdfghjkl;'",
    "zxcvbnm,./",
    "~!@#$%^&*()_+",
    "QWERTYUIOP{}|",
    "ASDFGHJKL:\"",
    "ZXCVBNM<>?",
);
const RU: &str = concat!(
    "ё1234567890-=",
    "йцукенгшщзхъ\\",
    "фывапролджэ",
    "ячсмитьбю.",
    "Ё!\"№;%:?*()_+",
    "ЙЦУКЕНГШЩЗХЪ/",
    "ФЫВАПРОЛДЖЭ",
    "ЯЧСМИТЬБЮ,",
);

pub fn flip(text: &str) -> String {
    // Раскладку определяем по буквам самого выделения. Текущая раскладка
    // Windows уже могла поменяться, а запятая и точка есть на обеих.
    let mut balance = 0_i64;
    for c in text.chars() {
        match c {
            'А'..='я' | 'ё' | 'Ё' => balance += 1,
            'A'..='Z' | 'a'..='z' => balance -= 1,
            _ => (),
        }
    }
    let russian = balance > 0 || (balance == 0 && text.contains('№'));
    let (from, to) = if russian { (RU, EN) } else { (EN, RU) };

    let keys: std::collections::HashMap<_, _> = from.chars().zip(to.chars()).collect();
    text.chars()
        .map(|c| keys.get(&c).copied().unwrap_or(c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples() {
        assert_eq!(flip("ghbdtn"), "привет");
        assert_eq!(flip("Ghbdtn? vbh!"), "Привет, мир!");
        assert_eq!(flip("Руддщб цщкдв!"), "Hello, world!");
    }

    #[test]
    fn all_physical_keys_both_ways() {
        assert_eq!(EN.chars().count(), 94);
        assert_eq!(RU.chars().count(), 94);
        assert_eq!(flip(EN), RU);
        assert_eq!(flip(RU), EN);
    }

    #[test]
    fn shift_and_punctuation() {
        assert_eq!(flip("`~[]{};:'\",.<>/?"), "ёЁхъХЪжЖэЭбюБЮ.,");
        assert_eq!(flip("№"), "#");
        assert_eq!(flip("Ёж, ёж."), "~;? `;/");
    }

    #[test]
    fn preserve_unmapped_characters_and_spacing() {
        assert_eq!(flip(""), "");
        assert_eq!(flip("\tGhbdtn\r\nVbh  42 🦀!"), "\tПривет\r\nМир  42 🦀!");
        assert_eq!(flip("1234 — café 🦀"), "1234 — сфаé 🦀");
        assert_eq!(flip("ghbdtn мир"), "привет мир");
    }
}
