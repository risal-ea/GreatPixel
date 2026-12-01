//! Cost estimates for the chat's cost readout. Unknown models show token counts only.

use crate::model::Usage;

/// (model id prefix, input $/MTok, output $/MTok). Cache reads bill at 5% of input, writes at 125%.
const PRICES: [(&str, f64, f64); 4] = [("claude-opus-5-5", 4.0, 20.0), ("claude-sonnet-5-5", 2.0, 10.0), ("claude-haiku-5-5", 0.10, 0.50), ("claude-fable-5-2", 8.0, 40.0)];

/// Estimated USD cost, if the model's price is known.
pub fn cost(model: &str, u: &Usage) -> Option<f64> {
    let &(_, input, output) = PRICES.iter().find(|(m, ..)| model.starts_with(m))?;
    let per = |tokens: u64, price: f64| tokens as f64 / 1_000_000.0 * price;
    Some(per(u.input, input) + per(u.output, output) + per(u.cache_read, input * 0.05) + per(u.cache_write, input * 1.25))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opus_cost() {
        let u = Usage { input: 1_000_000, output: 100_000, cache_read: 1_000_000, cache_write: 0 };
        assert!((cost("claude-opus-5-5", &u).unwrap() - (4.0 + 2.0 + 0.2)).abs() < 1e-9);
        assert!(cost("llama3", &u).is_none());
    }
}
