use freya::prelude::*;

use crate::{
    engine::{TxKind, TxView},
    ui::*,
};

/// Which transactions the list shows.
#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Cassis,
    Chain,
}

impl Filter {
    fn keeps(self, tx: &TxView) -> bool {
        match self {
            Filter::All => true,
            Filter::Cassis => tx.kind.cassis(),
            Filter::Chain => matches!(tx.kind, TxKind::Sent | TxKind::Received),
        }
    }
}

#[derive(PartialEq)]
pub struct TransactionsScreen;

impl Component for TransactionsScreen {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let filter = use_state(|| Filter::All);
        let txs = use_future({
            let engine = engine.clone();
            move || {
                let _ = refresh();
                let engine = engine.clone();
                async move { engine.transactions().await }
            }
        });

        let body: Element = match &*txs.state().read() {
            FutureState::Fulfilled(Ok(list)) => {
                let shown: Vec<TxView> =
                    list.iter().filter(|t| filter().keeps(t)).cloned().collect();
                if shown.is_empty() {
                    empty_state("No transactions here yet.").into_element()
                } else {
                    rect()
                        .width(Size::fill())
                        .padding((2., 16.))
                        .corner_radius(20.)
                        .background(palette().surface_secondary)
                        .child(tx_list(&shown))
                        .into_element()
                }
            }
            FutureState::Fulfilled(Err(error)) => notice(error.clone(), NEGATIVE).into_element(),
            _ => loading().into_element(),
        };

        ScrollView::new()
            .width(Size::fill())
            .height(Size::fill())
            .child(page_header("Activity", false))
            .child(
                rect()
                    .width(Size::fill())
                    .padding((4., 16., 24., 16.))
                    .spacing(14.)
                    .child(segmented(
                        filter,
                        &[
                            (Filter::All, "All"),
                            (Filter::Cassis, "Cassis"),
                            (Filter::Chain, "On chain"),
                        ],
                    ))
                    .child(body),
            )
    }
}
