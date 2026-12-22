# Legacy upstream release entry point retained only to fail closed.
# ArctaRust has no approved production release pipeline.
param([string]$Version, [string]$Notes)

throw 'ArctaRust release is disabled until a fork-specific release pipeline is reviewed and approved.'
