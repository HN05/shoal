use super::{BYTE_UNITS, Comparison, Op, Predicate, Value, one_or};
use crate::{Filter, Kind, Property, Refusal, Type};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Open,
    Close,
    Not,
    And,
    Or,
    Op(Op),
    /// A property's path or a state, such as `memory/free` or `done`.
    Word(String),
    /// Digits, with a fraction and a unit where it has them, as in `2.5GiB`.
    Quantity(String),
    Text(String),
}

pub(super) fn parse(whole: &str, kind: Kind, text: &str) -> Result<Predicate, Refusal> {
    let tokens = tokens(whole, text)?;
    let mut reading = Reading {
        whole,
        kind,
        tokens,
        at: 0,
    };
    let predicate = reading.any()?;
    match reading.next() {
        None => Ok(predicate),
        Some(token) => {
            Err(reading.refused(format!("`{}` follows a whole condition", shown(&token))))
        }
    }
}

fn tokens(whole: &str, text: &str) -> Result<Vec<Token>, Refusal> {
    let refused = |problem: String| Refusal::Predicate {
        text: whole.to_owned(),
        problem,
    };
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(char) = chars.next() {
        let token = match char {
            ' ' | '\t' => continue,
            '(' => Token::Open,
            ')' => Token::Close,
            '&' => Token::And,
            '|' => Token::Or,
            '!' | '<' | '>' if chars.next_if_eq(&'=').is_some() => Token::Op(match char {
                '!' => Op::Ne,
                '<' => Op::Le,
                _ => Op::Ge,
            }),
            '!' => Token::Not,
            '<' => Token::Op(Op::Lt),
            '>' => Token::Op(Op::Gt),
            '=' => Token::Op(Op::Eq),
            '"' => {
                let mut quoted = String::new();
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => quoted.extend(chars.next()),
                        Some(char) => quoted.push(char),
                        None => {
                            return Err(refused("a `\"` opens text that no `\"` closes".into()));
                        }
                    }
                }
                Token::Text(quoted)
            }
            first if first.is_ascii_digit() => {
                let mut quantity = String::from(first);
                while let Some(char) =
                    chars.next_if(|char| char.is_ascii_alphanumeric() || *char == '.')
                {
                    quantity.push(char);
                }
                Token::Quantity(quantity)
            }
            first if first.is_ascii_lowercase() => {
                let mut word = String::from(first);
                let in_word =
                    |char: &char| char.is_ascii_lowercase() || *char == '/' || *char == '_';
                while let Some(char) = chars.next_if(in_word) {
                    word.push(char);
                }
                Token::Word(word)
            }
            other => return Err(refused(format!("`{other}` has no meaning in a condition"))),
        };
        tokens.push(token);
    }
    Ok(tokens)
}

struct Reading<'a> {
    whole: &'a str,
    kind: Kind,
    tokens: Vec<Token>,
    at: usize,
}

/// One side of a comparison.
enum Operand {
    Property(Property),
    Value(Value),
}

impl Reading<'_> {
    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    fn eat(&mut self, token: &Token) -> bool {
        let found = self.tokens.get(self.at) == Some(token);
        if found {
            self.at += 1;
        }
        found
    }

    fn refused(&self, problem: String) -> Refusal {
        Refusal::Predicate {
            text: self.whole.to_owned(),
            problem,
        }
    }

    fn any(&mut self) -> Result<Predicate, Refusal> {
        let mut parts = vec![self.all()?];
        while self.eat(&Token::Or) {
            parts.push(self.all()?);
        }
        Ok(one_or(parts, Predicate::Any))
    }

    fn all(&mut self) -> Result<Predicate, Refusal> {
        let mut parts = vec![self.unary()?];
        while self.eat(&Token::And) {
            parts.push(self.unary()?);
        }
        Ok(one_or(parts, Predicate::All))
    }

    fn unary(&mut self) -> Result<Predicate, Refusal> {
        if self.eat(&Token::Not) {
            return Ok(Predicate::Not(Box::new(self.unary()?)));
        }
        if self.eat(&Token::Open) {
            let inner = self.any()?;
            return match self.eat(&Token::Close) {
                true => Ok(inner),
                false => Err(self.refused("a `(` opens a group that no `)` closes".into())),
            };
        }
        let first = self.next();
        let Some(Token::Op(op)) = self.tokens.get(self.at).cloned() else {
            return self.alone(first);
        };
        self.at += 1;
        let left = self.operand(first)?;
        let second = self.next();
        let right = self.operand(second)?;
        self.compared(left, op, right)
    }

    /// A word without a comparison: a state, or a property that is yes or
    /// no.
    fn alone(&self, token: Option<Token>) -> Result<Predicate, Refusal> {
        let Some(Token::Word(word)) = token else {
            return Err(self.refused(match token {
                None => "a condition ends where it needs a state or a comparison".into(),
                Some(token) => format!(
                    "`{}` stands where a state or a comparison belongs",
                    shown(&token)
                ),
            }));
        };
        if let Some(filter) = self.state(&word) {
            return Ok(Predicate::State(filter));
        }
        let property = self.property(&word)?;
        match property.value_type() {
            Type::Bool => Ok(Predicate::Holds(property)),
            other => Err(self.refused(format!(
                "`{word}` is {}, which needs a comparison, as in {}",
                described(other),
                example(property)
            ))),
        }
    }

    fn operand(&self, token: Option<Token>) -> Result<Operand, Refusal> {
        Ok(match token {
            Some(Token::Word(word)) if word == "true" || word == "false" => {
                Operand::Value(Value::Bool(word == "true"))
            }
            Some(Token::Word(word)) => match self.state(&word) {
                Some(_) => {
                    return Err(self.refused(format!(
                        "`{word}` is a state, which takes no comparison: write {word} or !{word}"
                    )));
                }
                None => Operand::Property(self.property(&word)?),
            },
            Some(Token::Quantity(quantity)) => Operand::Value(self.quantity(&quantity)?),
            Some(Token::Text(text)) => Operand::Value(Value::Text(text)),
            None => return Err(self.refused("a comparison ends without its second side".into())),
            Some(token) => {
                return Err(self.refused(format!(
                    "`{}` stands where a comparison needs a property or a value",
                    shown(&token)
                )));
            }
        })
    }

    fn compared(&self, left: Operand, op: Op, right: Operand) -> Result<Predicate, Refusal> {
        let (property, op, value) = match (left, right) {
            (Operand::Property(property), Operand::Value(value)) => (property, op, value),
            (Operand::Value(value), Operand::Property(property)) => (property, op.swapped(), value),
            _ => {
                return Err(self.refused(
                    "a comparison takes a property on one side and a value on the other".into(),
                ));
            }
        };
        let wanted = property.value_type();
        let given = value.value_type();
        if wanted != given {
            return Err(self.refused(match (wanted, given) {
                (Type::Bytes, Type::Number) => format!(
                    "`{property}` is a size, so its value takes a unit, as in {}",
                    example(property)
                ),
                _ => format!(
                    "`{property}` is {}, which compares with no {given}, as in {}",
                    described(wanted),
                    example(property)
                ),
            }));
        }
        if op.orders() && matches!(wanted, Type::Text | Type::Bool) {
            return Err(self.refused(format!(
                "`{property}` is {}, which compares only with = and !=",
                described(wanted)
            )));
        }
        Ok(Predicate::Compare(Comparison {
            property,
            op,
            value,
        }))
    }

    fn state(&self, word: &str) -> Option<Filter> {
        let filter = Filter::ALL
            .into_iter()
            .find(|filter| filter.name() == word)?;
        self.kind.filters().contains(&filter).then_some(filter)
    }

    fn property(&self, word: &str) -> Result<Property, Refusal> {
        let words: Vec<&str> = word.split('/').collect();
        let held = Property::of(self.kind);
        match held
            .iter()
            .find(|property| property.words() == words.as_slice())
        {
            Some(property) => Ok(*property),
            None => Err(Refusal::Condition {
                text: self.whole.to_owned(),
                kind: self.kind,
                word: word.to_owned(),
            }),
        }
    }

    fn quantity(&self, quantity: &str) -> Result<Value, Refusal> {
        let split = quantity.find(|char: char| char.is_ascii_alphabetic());
        let (digits, unit) = quantity.split_at(split.unwrap_or(quantity.len()));
        let malformed = || self.refused(format!("`{quantity}` is no number or size"));
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        let whole: u64 = whole.parse().map_err(|_| malformed())?;
        if unit.is_empty() {
            return match fraction.is_empty() && !digits.ends_with('.') {
                true => Ok(Value::Number(whole)),
                false => Err(self.refused(format!(
                    "`{quantity}` has a fraction, which only a size with a unit takes"
                ))),
            };
        }
        let Some((_, size)) = BYTE_UNITS.iter().find(|(name, _)| *name == unit) else {
            let units: Vec<&str> = BYTE_UNITS.iter().map(|(name, _)| *name).collect();
            return Err(self.refused(format!(
                "`{quantity}` has no unit a size takes: use {}",
                units.join(", ")
            )));
        };
        let bytes = whole.checked_mul(*size).ok_or_else(malformed)?;
        let fraction_bytes = match fraction {
            "" => 0,
            fraction => {
                let numerator: u64 = fraction.parse().map_err(|_| malformed())?;
                let places = u32::try_from(fraction.len()).map_err(|_| malformed())?;
                let denominator = 10u64.checked_pow(places).ok_or_else(malformed)?;
                let scaled = u128::from(numerator) * u128::from(*size) / u128::from(denominator);
                u64::try_from(scaled).map_err(|_| malformed())?
            }
        };
        let bytes = bytes.checked_add(fraction_bytes).ok_or_else(malformed)?;
        Ok(Value::Bytes(bytes))
    }
}

fn shown(token: &Token) -> String {
    match token {
        Token::Open => "(".into(),
        Token::Close => ")".into(),
        Token::Not => "!".into(),
        Token::And => "&".into(),
        Token::Or => "|".into(),
        Token::Op(op) => op.symbol().into(),
        Token::Word(word) | Token::Quantity(word) => word.clone(),
        Token::Text(text) => Value::Text(text.clone()).to_string(),
    }
}

fn described(of: Type) -> &'static str {
    match of {
        Type::Text => "text",
        Type::Number => "a number",
        Type::Bytes => "a size",
        Type::Bool => "yes or no",
    }
}

/// A comparison `property` takes, for a refusal to show.
fn example(property: Property) -> String {
    let value = match property.value_type() {
        Type::Text => "\"text\"",
        Type::Number => "80",
        Type::Bytes => "10GiB",
        Type::Bool => "true",
    };
    let op = match property.value_type() {
        Type::Number | Type::Bytes => "<",
        Type::Text | Type::Bool => "=",
    };
    format!("{property}{op}{value}")
}
