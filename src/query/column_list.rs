use crate::schema::{Column, Identifier};

mod sealed {
    pub trait IntoColumnList {
        fn into_column_names(self) -> Vec<crate::schema::Identifier>;
    }
}

/// One column or a tuple of columns, as in `INSERT INTO "t" ("a", "b")` or
/// `ON CONFLICT ("a", "b")`.
///
/// `Output` is the Rust shape of a row of those columns, which an
/// `INSERT ... SELECT` query must produce.
pub trait IntoColumnList: sealed::IntoColumnList {
    type Output;
}

impl<T> sealed::IntoColumnList for &Column<T> {
    fn into_column_names(self) -> Vec<Identifier> {
        vec![self.name.clone()]
    }
}

impl<T> IntoColumnList for &Column<T> {
    type Output = T;
}

macro_rules! tuple_columns {
    ($($item:ident),+) => {
        impl<$($item),+> sealed::IntoColumnList for ($(&Column<$item>,)+) {
            #[allow(non_snake_case)]
            fn into_column_names(self) -> Vec<Identifier> {
                let ($($item,)+) = self;
                vec![$($item.name.clone()),+]
            }
        }

        impl<$($item),+> IntoColumnList for ($(&Column<$item>,)+) {
            type Output = ($($item,)+);
        }
    };
}

tuple_columns!(A, B);
tuple_columns!(A, B, C);
tuple_columns!(A, B, C, D);
tuple_columns!(A, B, C, D, E);
tuple_columns!(A, B, C, D, E, F);
tuple_columns!(A, B, C, D, E, F, G);
tuple_columns!(A, B, C, D, E, F, G, H);
tuple_columns!(A, B, C, D, E, F, G, H, I);
tuple_columns!(A, B, C, D, E, F, G, H, I, J);
tuple_columns!(A, B, C, D, E, F, G, H, I, J, K);
tuple_columns!(A, B, C, D, E, F, G, H, I, J, K, L);

pub(crate) fn column_names<C: IntoColumnList>(columns: C) -> Vec<Identifier> {
    sealed::IntoColumnList::into_column_names(columns)
}
