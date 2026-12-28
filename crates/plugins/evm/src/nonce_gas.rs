//! EVM nonce, gas and fee-bound arithmetic.
//!
//! Fees are computed as EIP-1559 `maxFeePerGas` and
//! `maxPriorityFeePerGas` and bounded by a caller-supplied maximum total wei
//! amount. Overflow, priority above max fee, zero gas and fee bounds exceeded
//! are rejected before any transaction is built or signed.

use crate::EvmError;

/// One EIP-1559 fee quote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvmFeeQuote {
    max_fee_per_gas: u128,
    max_priority_fee_per_gas: u128,
}

impl EvmFeeQuote {
    pub fn new(max_fee_per_gas: u128, max_priority_fee_per_gas: u128) -> Result<Self, EvmError> {
        if max_fee_per_gas == 0 || max_priority_fee_per_gas > max_fee_per_gas {
            return Err(EvmError::FeeUnavailable);
        }
        Ok(Self {
            max_fee_per_gas,
            max_priority_fee_per_gas,
        })
    }

    /// Interpret one `eth_gasPrice` quantity as an EIP-1559 bound where the
    /// priority fee equals the quoted cap.
    pub fn from_gas_price(gas_price: u128) -> Result<Self, EvmError> {
        Self::new(gas_price, gas_price)
    }

    /// Build `maxFeePerGas = 2 * baseFee + priorityFee`.
    pub fn from_base_fee_and_priority(
        base_fee_per_gas: u128,
        max_priority_fee_per_gas: u128,
    ) -> Result<Self, EvmError> {
        if base_fee_per_gas == 0 {
            return Err(EvmError::FeeUnavailable);
        }
        let max_fee_per_gas = base_fee_per_gas
            .checked_mul(2)
            .and_then(|value| value.checked_add(max_priority_fee_per_gas))
            .ok_or(EvmError::FeeUnavailable)?;
        Self::new(max_fee_per_gas, max_priority_fee_per_gas)
    }

    pub fn max_fee_per_gas(&self) -> u128 {
        self.max_fee_per_gas
    }

    pub fn max_priority_fee_per_gas(&self) -> u128 {
        self.max_priority_fee_per_gas
    }

    /// Confirm this quote against gas limit and total wei bound.
    pub fn bind(&self, gas_limit: u64, max_total_fee_wei: u128) -> Result<EvmFeeBound, EvmError> {
        EvmFeeBound::new(
            gas_limit,
            self.max_fee_per_gas,
            self.max_priority_fee_per_gas,
            max_total_fee_wei,
        )
    }
}

/// Checked EIP-1559 gas limit and fee upper bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvmFeeBound {
    gas_limit: u64,
    max_fee_per_gas: u128,
    max_priority_fee_per_gas: u128,
    max_total_fee_wei: u128,
}

impl EvmFeeBound {
    pub fn new(
        gas_limit: u64,
        max_fee_per_gas: u128,
        max_priority_fee_per_gas: u128,
        max_total_fee_wei: u128,
    ) -> Result<Self, EvmError> {
        if gas_limit == 0 || max_fee_per_gas == 0 || max_priority_fee_per_gas > max_fee_per_gas {
            return Err(EvmError::FeeUnavailable);
        }
        let total = u128::from(gas_limit)
            .checked_mul(max_fee_per_gas)
            .ok_or(EvmError::FeeBoundExceeded)?;
        if total > max_total_fee_wei {
            return Err(EvmError::FeeBoundExceeded);
        }
        Ok(Self {
            gas_limit,
            max_fee_per_gas,
            max_priority_fee_per_gas,
            max_total_fee_wei,
        })
    }

    pub fn from_quote(
        gas_limit: u64,
        quote: &EvmFeeQuote,
        max_total_fee_wei: u128,
    ) -> Result<Self, EvmError> {
        quote.bind(gas_limit, max_total_fee_wei)
    }

    pub fn gas_limit(&self) -> u64 {
        self.gas_limit
    }

    pub fn max_fee_per_gas(&self) -> u128 {
        self.max_fee_per_gas
    }

    pub fn max_priority_fee_per_gas(&self) -> u128 {
        self.max_priority_fee_per_gas
    }

    pub fn max_total_fee_wei(&self) -> u128 {
        self.max_total_fee_wei
    }

    pub fn total_fee_wei(&self) -> u128 {
        u128::from(self.gas_limit) * self.max_fee_per_gas
    }
}
