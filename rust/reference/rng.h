/*
 * Fixed-seed xorshift64* sequence for fixture generators. Every generator
 * starts from the same seed, so a fixture is reproducible from its program.
 */

#ifndef REF_RNG_H
#define REF_RNG_H


static uint64_t  ref_rng_state = 0x6e67696e78727573ULL;   /* "nginxrus" */


static uint64_t
ref_rand(void)
{
    uint64_t  x;

    x = ref_rng_state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    ref_rng_state = x;

    return x * 0x2545f4914f6cdd1dULL;
}


static size_t
ref_rand_below(size_t n)
{
    return n ? (size_t) (ref_rand() % n) : 0;
}


#endif /* REF_RNG_H */
