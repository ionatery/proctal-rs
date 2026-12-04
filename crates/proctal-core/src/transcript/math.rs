//! Deterministic spoken-maths normaliser for FINAL caption text.
//!
//! Converts a small set of unambiguous spoken forms to LaTeX wrapped in `$...$`:
//! `x squared`, `square root of n`, `n log n`, `O of n squared`, `a over b`, and short
//! chains such as `x plus y equals z`. It is deliberately conservative: a span is only
//! converted when every operand is a single-letter variable, a digit string, or (in a few
//! positions) a number word, and the span has some mathematical signal beyond that. Text
//! that already contains `$` is left untouched.

struct Tok<'a> {
    lead: &'a str,
    core: &'a str,
    lower: String,
    trail: &'a str,
}

fn tokenise(text: &str) -> Vec<Tok<'_>> {
    text.split_whitespace()
        .map(|w| {
            let t = w.trim_start_matches(['(', '"', '\'', '[']);
            let lead = &w[..w.len() - t.len()];
            let c = t.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '"', '\'', ']']);
            Tok {
                lead,
                core: c,
                lower: c.to_lowercase(),
                trail: &t[c.len()..],
            }
        })
        .collect()
}

const OPS: [(&str, &str); 4] = [
    ("plus", "+"),
    ("minus", "-"),
    ("times", "\\times"),
    ("equals", "="),
];

fn number_word(w: &str) -> Option<&'static str> {
    Some(match w {
        "zero" => "0",
        "one" => "1",
        "two" => "2",
        "three" => "3",
        "four" => "4",
        "five" => "5",
        "six" => "6",
        "seven" => "7",
        "eight" => "8",
        "nine" => "9",
        "ten" => "10",
        _ => return None,
    })
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.len() <= 6 && s.chars().all(|c| c.is_ascii_digit())
}

/// Letters that are almost never ordinary English words when they stand alone.
fn is_var(core: &str) -> bool {
    matches!(
        core,
        "x" | "y"
            | "z"
            | "n"
            | "m"
            | "k"
            | "t"
            | "i"
            | "j"
            | "p"
            | "q"
            | "r"
            | "X"
            | "Y"
            | "Z"
            | "N"
            | "M"
            | "K"
            | "T"
    )
}

#[derive(Default)]
struct Out {
    latex: String,
    var: bool,
    strong: bool,
    elements: u32,
}

struct Parser<'a, 'b> {
    toks: &'b [Tok<'a>],
    start: usize,
}

impl<'a, 'b> Parser<'a, 'b> {
    /// Token `i` if it can belong to a span that began at `self.start`: no punctuation may
    /// sit between tokens (it ends the span) and only the first token may have a leading mark.
    fn at(&self, i: usize) -> Option<&'b Tok<'a>> {
        let t = self.toks.get(i)?;
        if i > self.start && (!self.toks[i - 1].trail.is_empty() || !t.lead.is_empty()) {
            return None;
        }
        Some(t)
    }

    fn word(&self, i: usize) -> Option<&'b str> {
        self.at(i).map(|t| t.lower.as_str())
    }

    /// A variable or digit string. Letters that are also English words or common labels need
    /// more evidence: `a` only before "squared"/"cubed", or before "over" at a clause start or
    /// after a maths word ("what is a over b"); `b`, `c`, `d` only before "squared"/"cubed" or
    /// as the denominator of "x over b".
    fn atom(&self, i: usize, words: bool) -> Option<(String, bool)> {
        let t = self.at(i)?;
        let next = self.word(i + 1);
        let powered = matches!(next, Some("squared" | "cubed"));
        let prev = i.checked_sub(1).map(|p| &self.toks[p]);
        if is_var(t.core) {
            return Some((t.core.to_string(), true));
        }
        let letter = match t.core {
            "a" => {
                powered
                    || (next == Some("over")
                        && prev.is_none_or(|p| {
                            !p.trail.is_empty()
                                || matches!(
                                    p.lower.as_str(),
                                    "is" | "equals" | "plus" | "minus" | "times" | "of"
                                )
                        }))
            }
            "b" | "c" | "d" => {
                powered
                    || (prev.is_some_and(|p| p.lower == "over")
                        && i >= 2
                        && (is_var(self.toks[i - 2].core) || self.toks[i - 2].core == "a"))
            }
            _ => false,
        };
        if letter {
            return Some((t.core.to_string(), true));
        }
        if is_digits(t.core) {
            return Some((t.core.to_string(), false));
        }
        if words {
            if let Some(n) = number_word(&t.lower) {
                return Some((n.to_string(), false));
            }
        }
        None
    }

    /// atom with an optional power: squared, cubed, "to the power of X".
    fn power(&self, i: usize, words: bool) -> Option<(String, bool, bool, usize)> {
        let (base, var) = self.atom(i, words)?;
        let mut j = i + 1;
        match self.word(j) {
            Some("squared") if var || is_digits(&base) => {
                return Some((format!("{base}^2"), var, true, j + 1))
            }
            Some("cubed") if var || is_digits(&base) => {
                return Some((format!("{base}^3"), var, true, j + 1))
            }
            Some("to")
                if self.word(j + 1) == Some("the")
                    && self.word(j + 2) == Some("power")
                    && self.word(j + 3) == Some("of") =>
            {
                j += 4;
                if let Some((e, _)) = self.atom(j, true) {
                    return Some((format!("{base}^{{{e}}}"), var, true, j + 1));
                }
            }
            _ => {}
        }
        Some((base, var, false, i + 1))
    }

    /// A term: power, optionally over another power (single-token operands only).
    fn term(&self, i: usize, words: bool) -> Option<(String, bool, bool, usize)> {
        let (a, var, strong, j) = self.power(i, words)?;
        if self.word(j) == Some("over") {
            if let Some((b, var2, _, k)) = self.power(j + 1, true) {
                // "one over two" is ordinary speech; bare numbers must be written as digits.
                let lit = |n: usize| is_digits(self.toks[n].core);
                if var || var2 || (lit(i) && lit(j + 1)) {
                    return Some((format!("\\frac{{{a}}}{{{b}}}"), var || var2, true, k));
                }
            }
        }
        Some((a, var, strong, j))
    }

    fn special(&self, i: usize, words: bool) -> Option<(String, bool, bool, usize)> {
        let w = self.word(i)?;
        if w == "square" && self.word(i + 1) == Some("root") && self.word(i + 2) == Some("of") {
            let (t, var, _, j) = self.term(i + 3, true)?;
            return Some((format!("\\sqrt{{{t}}}"), var, true, j));
        }
        if w == "log" {
            // log base B of T
            if self.word(i + 1) == Some("base") {
                let (b, _) = self.atom(i + 2, true)?;
                if self.word(i + 3) == Some("of") {
                    let (t, var, _, j) = self.term(i + 4, true)?;
                    return Some((format!("\\log_{{{b}}} {t}"), var, true, j));
                }
                return None;
            }
            let k = if self.word(i + 1) == Some("of") {
                i + 2
            } else {
                i + 1
            };
            let (t, var, _, j) = self.term(k, words)?;
            return Some((format!("\\log {t}"), var, false, j));
        }
        None
    }

    /// One chain element and whether it was a plain variable.
    fn element(&self, i: usize, words: bool) -> Option<(String, bool, bool, usize)> {
        self.special(i, words).or_else(|| self.term(i, words))
    }

    /// element (op element | implicit-log)*.
    fn chain(&self, words: bool) -> Option<(Out, usize)> {
        let mut out = Out::default();
        let mut i = self.start;
        let (l, v, s, j) = self.element(i, words)?;
        out.latex.push_str(&l);
        out.var |= v;
        out.strong |= s;
        out.elements = 1;
        i = j;
        let mut prev_plain_var = self.is_plain_var(self.start, i);
        loop {
            // implicit multiplication only for "n log n"
            if self.word(i) == Some("log") && prev_plain_var {
                if let Some((l, v, s, j)) = self.special(i, words) {
                    out.latex.push(' ');
                    out.latex.push_str(&l);
                    out.var |= v;
                    out.strong |= s;
                    out.elements += 1;
                    prev_plain_var = false;
                    i = j;
                    continue;
                }
            }
            let op = self.word(i).and_then(|w| {
                OPS.iter()
                    .find(|(n, _)| *n == w)
                    .map(|(_, sym)| (*sym, 1))
                    .or_else(|| {
                        (w == "divided" && self.word(i + 1) == Some("by")).then_some(("\\div", 2))
                    })
            });
            let Some((sym, len)) = op else { break };
            let Some((l, v, s, j)) = self.element(i + len, true) else {
                break;
            };
            out.latex.push_str(&format!(" {sym} {l}"));
            out.var |= v;
            out.strong |= s;
            out.elements += 1;
            prev_plain_var = self.is_plain_var(i + len, j);
            i = j;
        }
        Some((out, i))
    }

    fn is_plain_var(&self, from: usize, to: usize) -> bool {
        to == from + 1 && self.at(from).is_some_and(|t| is_var(t.core))
    }

    /// `O of <chain>` or `big O of <chain>`; number words are allowed ("O of one").
    fn big_o(&self) -> Option<(String, usize)> {
        let t = self.at(self.start)?;
        let of = if t.lower == "big"
            && self
                .at(self.start + 1)
                .is_some_and(|o| o.core == "O" || o.core == "o")
        {
            self.start + 2
        } else if t.core == "O" {
            self.start + 1
        } else {
            return None;
        };
        // `of` and the first operand must follow without punctuation in between.
        if self.word(of) != Some("of") || self.at(of + 1).is_none() {
            return None;
        }
        let (arg, j) = self.chain_from(of + 1)?;
        Some((format!("O({})", arg.latex), j))
    }

    fn chain_from(&self, from: usize) -> Option<(Out, usize)> {
        let p = Parser {
            toks: self.toks,
            start: from,
        };
        let (mut out, j) = p.chain(true)?;
        if out.latex.is_empty() {
            return None;
        }
        out.strong = true;
        Some((out, j))
    }
}

/// Rewrites spoken maths in `text` as `$...$` LaTeX spans.
pub fn normalise(text: &str) -> String {
    if text.contains('$') {
        return text.to_string();
    }
    let toks = tokenise(text);
    let mut out: Vec<String> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        let p = Parser {
            toks: &toks,
            start: i,
        };
        let found = p.big_o().or_else(|| {
            p.chain(false)
                .and_then(|(o, j)| (o.strong || (o.elements >= 2 && o.var)).then_some((o.latex, j)))
        });
        match found {
            Some((latex, j)) => {
                out.push(format!("{}${}${}", toks[i].lead, latex, toks[j - 1].trail));
                i = j;
            }
            None => {
                let t = &toks[i];
                out.push(format!("{}{}{}", t.lead, t.core, t.trail));
                i += 1;
            }
        }
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::normalise;

    #[test]
    fn converts_common_spoken_forms() {
        let cases = [
            ("x squared", "$x^2$"),
            ("y cubed", "$y^3$"),
            ("What is x squared?", "What is $x^2$?"),
            ("the square root of n", "the $\\sqrt{n}$"),
            ("the square root of 2.", "the $\\sqrt{2}$."),
            ("square root of x squared", "$\\sqrt{x^2}$"),
            ("This runs in n log n time", "This runs in $n \\log n$ time"),
            ("It is O of n squared.", "It is $O(n^2)$."),
            ("Big O of n", "$O(n)$"),
            ("big o of one", "$O(1)$"),
            ("O of log n", "$O(\\log n)$"),
            ("O of n log n", "$O(n \\log n)$"),
            ("O of n plus m", "$O(n + m)$"),
            ("O of n times m", "$O(n \\times m)$"),
            ("a over b", "$\\frac{a}{b}$"),
            ("x over y", "$\\frac{x}{y}$"),
            ("1 over 2", "$\\frac{1}{2}$"),
            ("x over two", "$\\frac{x}{2}$"),
            ("x squared over two", "$\\frac{x^2}{2}$"),
            ("x plus y equals z", "$x + y = z$"),
            ("n minus one", "$n - 1$"),
            ("x times 3 equals 6", "$x \\times 3 = 6$"),
            ("log base two of n", "$\\log_{2} n$"),
            ("x to the power of 3", "$x^{3}$"),
            ("4 squared", "$4^2$"),
            ("n squared, then n cubed", "$n^2$, then $n^3$"),
            ("Solve x plus 1 equals 4.", "Solve $x + 1 = 4$."),
            (
                "Why is the complexity O of n squared and not n log n?",
                "Why is the complexity $O(n^2)$ and not $n \\log n$?",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(normalise(input), expected, "input: {input}");
        }
    }

    #[test]
    fn leaves_ordinary_english_alone() {
        let cases = [
            "I chose a over b because it was simpler.",
            "Tell me about a time you led a team.",
            "What is the square root of a number?",
            "He went over two options with me.",
            "The log shows an error.",
            "Please log one entry per day.",
            "Walk me through your resume.",
            "One over two is not what I meant, it was the other one.",
            "I prefer a over the alternative.",
            "She said it was a squared-off room.",
            "Describe O of course the usual story.",
            "What is the order of the operations?",
            "We have two plus years of experience.",
            "I have 5 years of experience.",
            "He was over the moon.",
            "Is it big or small?",
            "I plus you equals we.",
            "Can you explain how a hash table works?",
            "Please square the room with the client.",
            "This is a root cause of the problem.",
            "I can log in at ten.",
            "What do you think of Python versus Go?",
            "We shipped it in 2 times the time.",
            "The big of the order",
            "It cost 10 times more.",
            "A over B was a good call.",
            "x",
            "",
        ];
        for input in cases {
            assert_eq!(normalise(input), input, "input: {input}");
        }
    }

    #[test]
    fn existing_latex_is_untouched() {
        assert_eq!(normalise("it is $x^2$ squared"), "it is $x^2$ squared");
    }
}
