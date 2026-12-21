//! The line logged when precedence drops a case twin names the metric the composition keeps.

use std::io::Write;
use std::sync::mpsc;

use sutura_domain::catalog::{CatalogPrecedence, DefinitionsByteBound};

use super::{assemble_weighted_bounded, declaring};

/// Hands every write to a channel, which is how a test reads a log without sharing a lock.
#[derive(Clone)]
struct Captured(mpsc::Sender<Vec<u8>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .send(buf.to_vec())
            .map_err(|closed| std::io::Error::new(std::io::ErrorKind::BrokenPipe, closed))?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The lines logged while `alpha` (spelling `recurring_revenue`) and `beta` (`Recurring_Revenue`)
/// compose at the given weights, in that contribution order.
fn logged(alpha: u32, beta: u32) -> String {
    let (sender, lines) = mpsc::channel();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || Captured(sender.clone()))
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        drop(
            assemble_weighted_bounded(
                &[
                    (declaring("alpha", "recurring_revenue"), CatalogPrecedence::new(alpha)),
                    (declaring("beta", "Recurring_Revenue"), CatalogPrecedence::new(beta)),
                ],
                &[],
                DefinitionsByteBound::default(),
            )
            .expect("unequal precedence resolves a folded twin"),
        );
    });
    String::from_utf8(lines.try_iter().flatten().collect()).expect("a log line is text")
}

#[test]
fn a_dropped_twin_is_logged_beside_the_spelling_that_won_whichever_arrived_first() {
    let later_loses = logged(10, 1);
    assert!(later_loses.contains(" metric=recurring_revenue "), "{later_loses}");
    assert!(later_loses.contains(" dropped_metric=Recurring_Revenue "), "{later_loses}");
    let earlier_loses = logged(1, 10);
    assert!(earlier_loses.contains(" metric=Recurring_Revenue "), "{earlier_loses}");
    assert!(
        earlier_loses.contains(" dropped_metric=recurring_revenue "),
        "{earlier_loses}"
    );
}
