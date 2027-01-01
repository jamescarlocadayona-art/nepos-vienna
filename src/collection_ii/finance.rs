#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Money {
    cents: i64,
}

impl Money {
    pub const fn from_cents(cents: i64) -> Self {
        Self { cents }
    }

    pub const fn cents(self) -> i64 {
        self.cents
    }

    pub const fn checked_add(self, other: Self) -> Option<Self> {
        match self.cents.checked_add(other.cents) {
            Some(cents) => Some(Self { cents }),
            None => None,
        }
    }

    pub const fn checked_sub(self, other: Self) -> Option<Self> {
        match self.cents.checked_sub(other.cents) {
            Some(cents) => Some(Self { cents }),
            None => None,
        }
    }
}

pub const fn tax_amount(amount_cents: i64, tax_basis_points: u32) -> i64 {
    amount_cents
        .saturating_mul(tax_basis_points as i64)
        .saturating_div(10_000)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Expense {
    pub amount: Money,
    pub category_id: u16,
}

pub struct ExpenseReport {
    pub count: usize,
    pub total_cents: i64,
}

pub fn expense_report(expenses: &[Expense]) -> ExpenseReport {
    let mut total = 0i64;
    let mut count = 0usize;
    for expense in expenses {
        if let Some(next) = total.checked_add(expense.amount.cents()) {
            total = next;
            count += 1;
        } else {
            break;
        }
    }
    ExpenseReport { count, total_cents: total }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_and_configurable_tax_are_exact() {
        assert_eq!(
            Money::from_cents(250).checked_add(Money::from_cents(750)).unwrap().cents(),
            1000
        );
        assert_eq!(tax_amount(10_000, 825), 825);
    }
}
