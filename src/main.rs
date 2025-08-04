use blstrs::Scalar;
use ff::Field;
use num_bigint::BigUint;
use num_traits::{One, Zero};
use rand::thread_rng;
use rayon::iter::IntoParallelIterator;
use rayon::iter::ParallelIterator;
use std::time::{Duration, Instant};
use once_cell::sync::Lazy;

const RUNS: usize = 1000;

fn calculate_standard_deviation(durations: &[Duration], mean: Duration) -> Duration {
    let mean_nanos = mean.as_nanos() as f64;
    let variance = durations
        .iter()
        .map(|&duration| {
            let duration_nanos = duration.as_nanos() as f64;
            let diff = duration_nanos - mean_nanos;
            diff * diff
        })
        .sum::<f64>()
        / durations.len() as f64;
    let std_dev_nanos = variance.sqrt();
    Duration::from_nanos(std_dev_nanos as u64)
}

fn benchmark<F>(_name: &str, sizes: &[u32], f: F)
where
    F: Fn(u32) -> (Duration, Duration),
{
    for &size in sizes {
        let mut mont_times = vec![];
        let mut naive_times = vec![];

        for _ in 0..RUNS {
            let (msm_time, naive_time) = f(size);
            mont_times.push(msm_time);
            naive_times.push(naive_time);
        }

        let avg_msm_time = mont_times.iter().sum::<Duration>() / (RUNS as u32);
        let avg_naive_time = naive_times.iter().sum::<Duration>() / (RUNS as u32);

        let msm_std_dev = calculate_standard_deviation(&mont_times, avg_msm_time);
        let naive_std_dev = calculate_standard_deviation(&naive_times, avg_naive_time);

        let naive_to_montgomery_ratio =
            (avg_naive_time.as_nanos() as f64) / (avg_msm_time.as_nanos() as f64);

        // println!(
        //     "Size: {} - Montgomery Average Time: {:?} - Montgomery Std Dev: {:?} - Naive Average Time: {:?} - Naive Std Dev: {:?} - Naive to Montgomery Ratio: {}",
        //     size, avg_msm_time, msm_std_dev, avg_naive_time, naive_std_dev, naive_to_montgomery_ratio
        // );

        println!(
            "| {} | {:?} | {:?} | {:?} | {:?} | {:.2} |",
            size,
            avg_msm_time,
            msm_std_dev,
            avg_naive_time,
            naive_std_dev,
            naive_to_montgomery_ratio
        );
    }
}

fn main() {
    let sizes = vec![
        10, 15, 20, 25, 30, 35, 40, 45, 50, 100, 200, 300, 400, 1000,
    ];

    benchmark("Montgomery multiplication", &sizes, |size| {
        let inputs = prepare_input(size);

        // Benchmark Montgomery approach
        let stopwatch = Instant::now();
        // Convert to scalars
        let scalars: Vec<Scalar> = inputs
            .iter()
            .map(|bs| Scalar::from_bytes_le(&bs).unwrap())
            .collect();
        // Get the final coefficients
        let result1s: Vec<Scalar> = get_final_poly_mont(scalars);
        // Back to bytes
        let result1: Vec<[u8; 32]> = result1s.iter().map(|s| s.to_bytes_le()).collect();

        // Done
        let msm_time = stopwatch.elapsed();

        // Benchmark naive approach
        let stopwatch = Instant::now();
        // Convert to integers
        let integers: Vec<BigUint> = inputs
            .into_iter()
            .map(|bs| BigUint::from_bytes_le(&bs))
            .collect();

        let result2i = get_final_poly_naive(integers);

        let result2: Vec<[u8; 32]> = result2i.iter().map(|i| biguint_to_32bytes_le(i)).collect();

        let naive_time = stopwatch.elapsed();

        assert_eq!(result1, result2);

        (msm_time, naive_time)
    });

    // Multiply a list of n coefficients that belong to a binomial each to get a final polynomial of degree n+1
    // Example: for (x+2)(x+3)(x+5)(x+7)(x+11)=x^5 + 28 x^4 + 288 x^3 + 1358 x^2 + 2927 x + 2310
    fn get_final_poly_mont(binomial_poly: Vec<Scalar>) -> Vec<Scalar> {
        fn go(acc: Vec<Scalar>, term: &Scalar) -> Vec<Scalar> {
            let mut shifted_poly = acc.clone();
            shifted_poly.insert(0, Scalar::from(0));

            let mut foo = acc.clone();
            foo.push(Scalar::from(0));

            let multiplied_poly: Vec<Scalar> = foo.into_iter().map(|x| x * term).collect();

            shifted_poly
                .into_iter()
                .zip(multiplied_poly.iter())
                .map(|(x, y)| x + y)
                .collect()
        }
        binomial_poly.iter().fold(vec![Scalar::from(1)], go)
    }

    static BLS12_381_SCALAR_PRIME: Lazy<BigUint> = Lazy::new(|| {
        BigUint::parse_bytes(
            b"52435875175126190479447740508185965837690552500527637822603658699938581184513",
            10,
        )
            .expect("invalid constant value")
    });

    // Multiply a list of n coefficients that belong to a binomial each to get a final polynomial of degree n+1
    // Example: for (x+2)(x+3)(x+5)(x+7)(x+11)=x^5 + 28 x^4 + 288 x^3 + 1358 x^2 + 2927 x + 2310
    fn get_final_poly_naive(binomial_poly: Vec<BigUint>) -> Vec<BigUint> {
        fn go(acc: Vec<BigUint>, term: &BigUint) -> Vec<BigUint> {

            let mut shifted_poly = acc.clone();
            shifted_poly.insert(0, BigUint::zero());

            let mut foo = acc.clone();
            foo.push(BigUint::zero());

            let multiplied_poly: Vec<BigUint> = foo
                .into_iter()
                .map(|x| x * term)
                .map(|e| e % &*BLS12_381_SCALAR_PRIME)
                .collect();

            shifted_poly
                .into_iter()
                .zip(multiplied_poly.iter())
                .map(|(x, y)| x + y)
                .map(|e| &e % &*BLS12_381_SCALAR_PRIME)
                .collect()
        }
        binomial_poly.iter().fold(vec![BigUint::one()], go)
    }

    pub fn prepare_input(size: u32) -> Vec<[u8; 32]> {
        let mut rng = thread_rng();

        // Generate random scalars
        let scalars: Vec<Scalar> = (0..size).map(|_| Scalar::random(&mut rng)).collect();

        // Convert scalars to bytes, since these are what is typically we
        // have initially onchain (say, blake2b_224 output)
        scalars.into_par_iter().map(|s| s.to_bytes_le()).collect()
    }

    fn biguint_to_32bytes_le(value: &BigUint) -> [u8; 32] {
        let mut bytes = value.to_bytes_le();
        bytes.resize(32, 0); // pad with zeros if shorter

        let mut array = [0u8; 32];
        array.copy_from_slice(&bytes[..32]);
        array
    }
}
