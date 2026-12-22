use crate::ast;

use super::IntoExpression;

mod sealed {
    pub trait IntoExpressionList {
        fn into_expression_list(self) -> Vec<crate::ast::Expression>;
    }
}

/// One expression or a tuple of expressions, as used by `GROUP BY` and `DISTINCT ON`.
pub trait IntoExpressionList: sealed::IntoExpressionList {}

impl<E: IntoExpression> sealed::IntoExpressionList for E {
    fn into_expression_list(self) -> Vec<ast::Expression> {
        vec![self.into_expression()]
    }
}

impl<E: IntoExpression> IntoExpressionList for E {}

macro_rules! tuple_expression_list {
    ($($item:ident),+) => {
        impl<$($item: IntoExpression),+> sealed::IntoExpressionList for ($($item,)+) {
            #[allow(non_snake_case)]
            fn into_expression_list(self) -> Vec<ast::Expression> {
                let ($($item,)+) = self;
                vec![$($item.into_expression()),+]
            }
        }

        impl<$($item: IntoExpression),+> IntoExpressionList for ($($item,)+) {}
    };
}

tuple_expression_list!(A, B);
tuple_expression_list!(A, B, C);
tuple_expression_list!(A, B, C, D);
tuple_expression_list!(A, B, C, D, E);
tuple_expression_list!(A, B, C, D, E, F);
tuple_expression_list!(A, B, C, D, E, F, G);
tuple_expression_list!(A, B, C, D, E, F, G, H);

pub(crate) fn expression_list<L: IntoExpressionList>(list: L) -> Vec<ast::Expression> {
    sealed::IntoExpressionList::into_expression_list(list)
}
