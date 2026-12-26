//! Parser for the part of XPath 2.0 that the stylesheets of SpotBugs use.

pub use super::expression::{Axis, Expr, NodeTest};
use super::token::{tokenize, Token};

pub type Result<T> = std::result::Result<T, String>;

const COMPARISONS: [&str; 6] = ["!=", "<=", ">=", "=", "<", ">"];

struct Parser {
    tokens: Vec<Token>,
    position: usize,
}

pub fn parse(text: &str) -> Result<Expr> {
    let mut parser = Parser { tokens: tokenize(text)?, position: 0 };
    let expression = parser.sequence()?;
    match parser.tokens.get(parser.position) {
        None => Ok(expression),
        Some(token) => Err(format!("unexpected {token:?} in the XPath expression {text}")),
    }
}

impl Parser {
    fn takes(&mut self, symbol: &'static str) -> bool {
        let found = self.tokens.get(self.position) == Some(&Token::Symbol(symbol));
        self.position += usize::from(found);
        found
    }

    fn takes_word(&mut self, word: &str) -> bool {
        let found =
            matches!(self.tokens.get(self.position), Some(Token::Name(name)) if name == word);
        self.position += usize::from(found);
        found
    }

    fn expect(&mut self, symbol: &'static str) -> Result<()> {
        let next = self.tokens.get(self.position).cloned();
        if self.takes(symbol) {
            Ok(())
        } else {
            Err(format!("expected {symbol} in an XPath expression, found {next:?}"))
        }
    }

    fn is_symbol_after(&self, distance: usize, symbol: &'static str) -> bool {
        self.tokens.get(self.position + distance) == Some(&Token::Symbol(symbol))
    }

    fn sequence(&mut self) -> Result<Expr> {
        let mut items = vec![self.single()?];
        while self.takes(",") {
            items.push(self.single()?);
        }
        Ok(if items.len() == 1 { items.remove(0) } else { Expr::Sequence(items) })
    }

    fn single(&mut self) -> Result<Expr> {
        let is_if = self.tokens.get(self.position) == Some(&Token::Name("if".to_owned()));
        if !is_if || !self.is_symbol_after(1, "(") {
            return self.or();
        }
        self.position += 2;
        let condition = self.sequence()?;
        self.expect(")")?;
        let mut branch = |word| {
            if !self.takes_word(word) {
                return Err(format!("expected {word} in an XPath expression"));
            }
            self.single().map(Box::new)
        };
        let (then, other) = (branch("then")?, branch("else")?);
        Ok(Expr::If(Box::new(condition), then, other))
    }

    fn or(&mut self) -> Result<Expr> {
        let mut left = self.and()?;
        while self.takes_word("or") {
            left = Expr::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr> {
        let mut left = self.comparison()?;
        while self.takes_word("and") {
            left = Expr::And(Box::new(left), Box::new(self.comparison()?));
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Expr> {
        let left = self.sum()?;
        match COMPARISONS.into_iter().find(|symbol| self.takes(symbol)) {
            Some(operator) => {
                Ok(Expr::Compare(operator, Box::new(left), Box::new(self.sum()?)))
            }
            None => Ok(left),
        }
    }

    fn sum(&mut self) -> Result<Expr> {
        let mut left = self.product()?;
        while let Some(operator) = ["+", "-"].into_iter().find(|symbol| self.takes(symbol)) {
            left = Expr::Arithmetic(operator, Box::new(left), Box::new(self.product()?));
        }
        Ok(left)
    }

    fn product(&mut self) -> Result<Expr> {
        let mut left = self.path()?;
        loop {
            let operator = if self.takes("*") {
                "*"
            } else if self.takes_word("div") {
                "div"
            } else if self.takes_word("mod") {
                "mod"
            } else {
                return Ok(left);
            };
            left = Expr::Arithmetic(operator, Box::new(left), Box::new(self.path()?));
        }
    }

    fn path(&mut self) -> Result<Expr> {
        let mut path = if self.takes("//") {
            let below = descendants(Expr::Root);
            Expr::Path(Box::new(below), Box::new(self.step()?))
        } else if self.takes("/") {
            if !self.starts_step() {
                return Ok(Expr::Root);
            }
            Expr::Path(Box::new(Expr::Root), Box::new(self.step()?))
        } else {
            self.step()?
        };
        loop {
            if self.takes("//") {
                path = descendants(path);
            } else if !self.takes("/") {
                return Ok(path);
            }
            path = Expr::Path(Box::new(path), Box::new(self.step()?));
        }
    }

    fn starts_step(&self) -> bool {
        match self.tokens.get(self.position) {
            Some(Token::Symbol(symbol)) => matches!(*symbol, "@" | "*" | "." | ".." | "(" | "$"),
            Some(_) => true,
            None => false,
        }
    }

    fn step(&mut self) -> Result<Expr> {
        if self.takes("..") {
            return Ok(Expr::Step(Axis::Parent, NodeTest::AnyNode, self.predicates()?));
        }
        if self.takes("@") {
            return self.axis_step(Axis::Attribute);
        }
        let is_name = matches!(self.tokens.get(self.position), Some(Token::Name(_)));
        if is_name && self.is_symbol_after(1, "::") {
            let axis = match &self.tokens[self.position] {
                Token::Name(name) if name == "parent" => Axis::Parent,
                Token::Name(name) if name == "child" => Axis::Child,
                Token::Name(name) if name == "attribute" => Axis::Attribute,
                Token::Name(name) if name == "descendant-or-self" => Axis::DescendantOrSelf,
                other => return Err(format!("the XPath axis {other:?} is not ported")),
            };
            self.position += 2;
            return self.axis_step(axis);
        }
        let is_test = matches!(self.tokens.get(self.position),
            Some(Token::Name(name)) if name == "text" || name == "node");
        if self.is_symbol_after(0, "*") || is_name && (is_test || !self.is_symbol_after(1, "(")) {
            return self.axis_step(Axis::Child);
        }
        let primary = self.primary()?;
        let predicates = self.predicates()?;
        Ok(match predicates.is_empty() {
            true => primary,
            false => Expr::Filter(Box::new(primary), predicates),
        })
    }

    fn axis_step(&mut self, axis: Axis) -> Result<Expr> {
        let test = if self.takes("*") {
            NodeTest::AnyName
        } else {
            match self.tokens.get(self.position).cloned() {
                Some(Token::Name(name)) => {
                    self.position += 1;
                    if self.takes("(") {
                        self.expect(")")?;
                        if name == "text" { NodeTest::AnyText } else { NodeTest::AnyNode }
                    } else {
                        NodeTest::Name(name)
                    }
                }
                other => return Err(format!("expected a name in an XPath step, found {other:?}")),
            }
        };
        Ok(Expr::Step(axis, test, self.predicates()?))
    }

    fn predicates(&mut self) -> Result<Vec<Expr>> {
        let mut found = Vec::new();
        while self.takes("[") {
            found.push(self.sequence()?);
            self.expect("]")?;
        }
        Ok(found)
    }

    fn primary(&mut self) -> Result<Expr> {
        let token = self.tokens.get(self.position).cloned();
        self.position += 1;
        Ok(match token {
            Some(Token::Text(text)) => Expr::Text(text),
            Some(Token::Number(digits)) => {
                let invalid = |_| format!("invalid number {digits}");
                if digits.contains('.') {
                    Expr::Decimal(digits.parse().map_err(invalid)?)
                } else {
                    Expr::Integer(digits.parse().map_err(|_| format!("invalid number {digits}"))?)
                }
            }
            Some(Token::Symbol(".")) => Expr::Context,
            Some(Token::Symbol("$")) => match self.tokens.get(self.position).cloned() {
                Some(Token::Name(name)) => {
                    self.position += 1;
                    Expr::Variable(name)
                }
                other => return Err(format!("expected a variable name, found {other:?}")),
            },
            Some(Token::Symbol("(")) => {
                if self.takes(")") {
                    return Ok(Expr::Sequence(Vec::new()));
                }
                let inner = self.sequence()?;
                self.expect(")")?;
                inner
            }
            Some(Token::Name(name)) => {
                self.expect("(")?;
                let mut arguments = Vec::new();
                while !self.takes(")") {
                    if !arguments.is_empty() {
                        self.expect(",")?;
                    }
                    arguments.push(self.single()?);
                }
                Expr::Call(name, arguments)
            }
            other => return Err(format!("unexpected {other:?} in an XPath expression")),
        })
    }
}

fn descendants(from: Expr) -> Expr {
    let step = Expr::Step(Axis::DescendantOrSelf, NodeTest::AnyNode, Vec::new());
    Expr::Path(Box::new(from), Box::new(step))
}
