use crate::ast::{Nulls, OrderItem};

/// One `ORDER BY` item, created with `asc()` or `desc()`.
#[derive(Clone, Debug)]
pub struct Ordering {
    pub(crate) item: OrderItem,
}

impl Ordering {
    pub(crate) fn new(item: OrderItem) -> Self {
        Self { item }
    }

    /// `NULLS FIRST`. PostgreSQL's default puts NULL last for `ASC` and
    /// first for `DESC`.
    pub fn nulls_first(mut self) -> Self {
        self.item.nulls = Some(Nulls::First);
        self
    }

    /// `NULLS LAST`.
    pub fn nulls_last(mut self) -> Self {
        self.item.nulls = Some(Nulls::Last);
        self
    }
}

mod sealed {
    pub trait IntoOrderings {
        fn into_orderings(self) -> Vec<crate::ast::OrderItem>;
    }
}

/// One ordering, a tuple of orderings or a `Vec` of orderings for `ORDER BY`.
pub trait IntoOrderings: sealed::IntoOrderings {}

impl sealed::IntoOrderings for Ordering {
    fn into_orderings(self) -> Vec<OrderItem> {
        vec![self.item]
    }
}

impl IntoOrderings for Ordering {}

impl sealed::IntoOrderings for Vec<Ordering> {
    fn into_orderings(self) -> Vec<OrderItem> {
        self.into_iter().map(|ordering| ordering.item).collect()
    }
}

impl IntoOrderings for Vec<Ordering> {}

macro_rules! tuple_orderings {
    ($($binding:ident),+) => {
        impl sealed::IntoOrderings for ($(tuple_orderings!(@ordering $binding),)+) {
            fn into_orderings(self) -> Vec<OrderItem> {
                let ($($binding,)+) = self;
                vec![$($binding.item),+]
            }
        }

        impl IntoOrderings for ($(tuple_orderings!(@ordering $binding),)+) {}
    };
    (@ordering $binding:ident) => {
        Ordering
    };
}

tuple_orderings!(a, b);
tuple_orderings!(a, b, c);
tuple_orderings!(a, b, c, d);
tuple_orderings!(a, b, c, d, e);
tuple_orderings!(a, b, c, d, e, f);
tuple_orderings!(a, b, c, d, e, f, g);
tuple_orderings!(a, b, c, d, e, f, g, h);

pub(crate) fn order_items<L: IntoOrderings>(orderings: L) -> Vec<OrderItem> {
    sealed::IntoOrderings::into_orderings(orderings)
}
