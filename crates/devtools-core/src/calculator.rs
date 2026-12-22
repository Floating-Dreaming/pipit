//! Bounded arithmetic evaluator shared by the host and plugin packages.

const MAX_INPUT_BYTES: usize = 512;
const MAX_INPUT_CHARS: usize = 128;
const MAX_DEPTH: usize = 32;
const SIGNIFICANT_DIGITS: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub struct Calculation {
    pub expression: String,
    pub value: String,
}

pub fn evaluate(query: &str) -> Option<Calculation> {
    if query.len() > MAX_INPUT_BYTES {
        return None;
    }

    let expression = query.trim();
    if expression.is_empty() || expression.chars().count() > MAX_INPUT_CHARS {
        return None;
    }

    let normalized = normalize(expression);
    if !has_arithmetic_feature(&normalized) {
        return None;
    }

    let value = Parser::new(&normalized).parse()?;
    Some(Calculation {
        expression: expression.to_owned(),
        value: format_number(value)?,
    })
}

fn normalize(input: &str) -> Vec<char> {
    input
        .chars()
        .filter(|character| !character.is_whitespace())
        .map(|character| match character {
            '＋' => '+',
            '－' | '−' => '-',
            '×' | '＊' => '*',
            '÷' | '／' => '/',
            '（' => '(',
            '）' => ')',
            '％' => '%',
            '＾' => '^',
            '．' => '.',
            '０'..='９' => char::from(b'0' + (character as u32 - '０' as u32) as u8),
            character => character,
        })
        .collect()
}

fn has_arithmetic_feature(input: &[char]) -> bool {
    let mut index = 0;
    while let Some(&character) = input.get(index) {
        if matches!(character, '+' | '-' | '*' | '/' | '^' | '%' | '(' | ')') {
            return true;
        }

        if character.is_ascii_alphabetic() {
            let start = index;
            index += 1;
            while input
                .get(index)
                .is_some_and(|character| character.is_ascii_alphanumeric() || *character == '_')
            {
                index += 1;
            }
            if matches_name(&input[start..index], "sqrt")
                || matches_name(&input[start..index], "abs")
            {
                return true;
            }
            continue;
        }

        index += 1;
    }
    false
}

fn matches_name(input: &[char], expected: &str) -> bool {
    input.len() == expected.len()
        && input
            .iter()
            .zip(expected.chars())
            .all(|(actual, expected)| actual.eq_ignore_ascii_case(&expected))
}

struct Parser<'a> {
    input: &'a [char],
    position: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a [char]) -> Self {
        Self { input, position: 0 }
    }

    fn parse(mut self) -> Option<f64> {
        let value = finite(self.parse_additive(0)?)?;
        (self.position == self.input.len()).then_some(value)
    }

    fn parse_additive(&mut self, depth: usize) -> Option<f64> {
        let mut value = self.parse_multiplicative(depth)?;

        loop {
            if self.consume('+') {
                let right = self.parse_multiplicative(depth)?;
                value = finite(value + right)?;
            } else if self.consume('-') {
                let right = self.parse_multiplicative(depth)?;
                value = finite(value - right)?;
            } else {
                return Some(value);
            }
        }
    }

    fn parse_multiplicative(&mut self, depth: usize) -> Option<f64> {
        let mut value = self.parse_unary(depth)?;

        loop {
            if self.consume('*') {
                let right = self.parse_unary(depth)?;
                value = finite(value * right)?;
            } else if self.consume('/') {
                let right = self.parse_unary(depth)?;
                if right == 0.0 {
                    return None;
                }
                value = finite(value / right)?;
            } else {
                return Some(value);
            }
        }
    }

    fn parse_unary(&mut self, depth: usize) -> Option<f64> {
        if self.consume('+') {
            return self.parse_unary(child_depth(depth)?);
        }
        if self.consume('-') {
            return finite(-self.parse_unary(child_depth(depth)?)?);
        }
        self.parse_power(depth)
    }

    fn parse_power(&mut self, depth: usize) -> Option<f64> {
        let base = self.parse_postfix(depth)?;
        if !self.consume('^') {
            return Some(base);
        }

        let exponent = self.parse_unary(child_depth(depth)?)?;
        finite(base.powf(exponent))
    }

    fn parse_postfix(&mut self, depth: usize) -> Option<f64> {
        let mut value = self.parse_primary(depth)?;
        while self.consume('%') {
            value = finite(value / 100.0)?;
        }
        Some(value)
    }

    fn parse_primary(&mut self, depth: usize) -> Option<f64> {
        if self.consume('(') {
            let value = self.parse_additive(child_depth(depth)?)?;
            return self.consume(')').then_some(value);
        }

        if self
            .peek()
            .is_some_and(|character| character.is_ascii_digit() || character == '.')
        {
            return self.parse_number();
        }

        let name = self.parse_name()?;
        if !matches!(name.as_str(), "sqrt" | "abs") || !self.consume('(') {
            return None;
        }

        let argument = self.parse_additive(child_depth(depth)?)?;
        if !self.consume(')') {
            return None;
        }

        match name.as_str() {
            "sqrt" if argument >= 0.0 => finite(argument.sqrt()),
            "abs" => finite(argument.abs()),
            _ => None,
        }
    }

    fn parse_number(&mut self) -> Option<f64> {
        let start = self.position;
        let mut has_digit = false;

        while self
            .peek()
            .is_some_and(|character| character.is_ascii_digit())
        {
            has_digit = true;
            self.position += 1;
        }

        if self.consume('.') {
            while self
                .peek()
                .is_some_and(|character| character.is_ascii_digit())
            {
                has_digit = true;
                self.position += 1;
            }
        }

        if !has_digit {
            return None;
        }

        let literal = self.input.get(start..self.position)?;
        let literal = literal.iter().collect::<String>();
        finite(literal.parse::<f64>().ok()?)
    }

    fn parse_name(&mut self) -> Option<String> {
        let start = self.position;
        if !self
            .peek()
            .is_some_and(|character| character.is_ascii_alphabetic())
        {
            return None;
        }
        self.position += 1;

        while self
            .peek()
            .is_some_and(|character| character.is_ascii_alphanumeric() || character == '_')
        {
            self.position += 1;
        }

        let name = self.input.get(start..self.position)?;
        Some(name.iter().map(char::to_ascii_lowercase).collect())
    }

    fn peek(&self) -> Option<char> {
        self.input.get(self.position).copied()
    }

    fn consume(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.position += 1;
            true
        } else {
            false
        }
    }
}

fn child_depth(depth: usize) -> Option<usize> {
    let next = depth.checked_add(1)?;
    (next <= MAX_DEPTH).then_some(next)
}

fn finite(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

fn format_number(value: f64) -> Option<String> {
    let finite_value = finite(value)?;
    let value = if finite_value == 0.0 {
        0.0
    } else {
        finite_value
    };

    let scientific = format!("{value:.precision$e}", precision = SIGNIFICANT_DIGITS - 1);
    let rounded = scientific
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())?;
    let (_, exponent) = scientific.split_once('e')?;
    let exponent = exponent.parse::<i32>().ok()?;

    if (-12..=15).contains(&exponent) {
        let decimal_places = (SIGNIFICANT_DIGITS as i32 - 1 - exponent).max(0) as usize;
        Some(trim_decimal_zeros(&format!("{rounded:.decimal_places$}")))
    } else {
        let (mantissa, _) = scientific.split_once('e')?;
        Some(format!("{}e{exponent}", trim_decimal_zeros(mantissa)))
    }
}

fn trim_decimal_zeros(value: &str) -> String {
    let Some((integer, fraction)) = value.split_once('.') else {
        return value.to_owned();
    };

    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        integer.to_owned()
    } else {
        format!("{integer}.{fraction}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(query: &str) -> Option<String> {
        evaluate(query).map(|calculation| calculation.value)
    }

    #[test]
    fn respects_operator_precedence_and_associativity() {
        assert_eq!(value("2 + 3 * 4").as_deref(), Some("14"));
        assert_eq!(value("10 - 6 / 2").as_deref(), Some("7"));
        assert_eq!(value("8 / 4 / 2").as_deref(), Some("1"));
        assert_eq!(value("2 + 3 * 4 - 5").as_deref(), Some("9"));
    }

    #[test]
    fn evaluates_parentheses_and_negative_numbers() {
        assert_eq!(value("(2 + 3) * 4").as_deref(), Some("20"));
        assert_eq!(value("((10)) + (-3)").as_deref(), Some("7"));
        assert_eq!(value("--5 + +2").as_deref(), Some("7"));
        assert_eq!(value("-2^2").as_deref(), Some("-4"));
        assert_eq!(value("(-2)^2").as_deref(), Some("4"));
        assert_eq!(value("2^-2").as_deref(), Some("0.25"));
        assert_eq!(value("-2^-2").as_deref(), Some("-0.25"));
    }

    #[test]
    fn accepts_leading_and_trailing_decimal_points() {
        assert_eq!(value(".5 + .5").as_deref(), Some("1"));
        assert_eq!(value("5. + .25").as_deref(), Some("5.25"));
    }

    #[test]
    fn exponentiation_is_right_associative() {
        assert_eq!(value("2^3^2").as_deref(), Some("512"));
        assert_eq!(value("9^0.5").as_deref(), Some("3"));
    }

    #[test]
    fn postfix_percent_divides_by_one_hundred() {
        assert_eq!(value("50%").as_deref(), Some("0.5"));
        assert_eq!(value("200 * 10%").as_deref(), Some("20"));
        assert_eq!(value("100 + 50%").as_deref(), Some("100.5"));
        assert_eq!(value("10%%").as_deref(), Some("0.001"));
    }

    #[test]
    fn supports_sqrt_and_abs() {
        assert_eq!(value("sqrt(9 + 16)").as_deref(), Some("5"));
        assert_eq!(value("abs(-3.5)").as_deref(), Some("3.5"));
        assert_eq!(value("SQRT(81)").as_deref(), Some("9"));
        assert_eq!(value("abs(sqrt(16) - 9)").as_deref(), Some("5"));
    }

    #[test]
    fn accepts_fullwidth_operators_digits_and_chinese_spaces() {
        assert_eq!(value("　１２　＋　３×４　").as_deref(), Some("24"));
        assert_eq!(value("8 ÷ 2 － 1").as_deref(), Some("3"));
        assert_eq!(value("（２＋３）×４").as_deref(), Some("20"));
        assert_eq!(value("7 ＊ 6").as_deref(), Some("42"));
    }

    #[test]
    fn preserves_the_trimmed_original_expression() {
        let calculation = evaluate("  1 ＋ 2  ").unwrap();
        assert_eq!(calculation.expression, "1 ＋ 2");
        assert_eq!(calculation.value, "3");
    }

    #[test]
    fn rejects_division_by_zero_and_non_finite_results() {
        assert_eq!(value("1 / 0"), None);
        assert_eq!(value("1 ÷ (2 - 2)"), None);
        assert_eq!(value("sqrt(-1)"), None);
        assert_eq!(value("10^1000"), None);
        assert_eq!(value("0^-1"), None);
    }

    #[test]
    fn rejects_plain_text_plain_numbers_and_malformed_expressions() {
        for query in [
            "", "42", "3.14", "hello", "sqrt", "sqrt 9", "()", "1 +", "1abc + 2", "1 2", "1e3 + 0",
            "(1 + 2", "1 + 2)",
        ] {
            assert_eq!(evaluate(query), None, "query should be rejected: {query:?}");
        }
    }

    #[test]
    fn enforces_input_length_and_nesting_limits() {
        let long_query = format!("{}1", "1+".repeat(MAX_INPUT_CHARS));
        assert_eq!(evaluate(&long_query), None);

        let accepted_depth = format!("{}1{}", "(".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH));
        assert_eq!(value(&accepted_depth).as_deref(), Some("1"));

        let excessive_depth = format!(
            "{}1{}",
            "(".repeat(MAX_DEPTH + 1),
            ")".repeat(MAX_DEPTH + 1)
        );
        assert_eq!(evaluate(&excessive_depth), None);

        let excessive_unary = format!("{}1", "-".repeat(MAX_DEPTH + 1));
        assert_eq!(evaluate(&excessive_unary), None);
    }

    #[test]
    fn formats_results_compactly_and_without_trailing_zeroes() {
        assert_eq!(value("0.1 + 0.2").as_deref(), Some("0.3"));
        assert_eq!(value("10 / 4").as_deref(), Some("2.5"));
        assert_eq!(value("4 / 2").as_deref(), Some("2"));
        assert_eq!(value("1 / 3").as_deref(), Some("0.3333333333"));
        assert_eq!(value("12345678901 + 0").as_deref(), Some("12345678900"));
        assert_eq!(value("1 / 10000000000").as_deref(), Some("0.0000000001"));
        assert_eq!(value("10^20 + 0").as_deref(), Some("1e20"));
    }
}
