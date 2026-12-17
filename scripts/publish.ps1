# Legacy upstream publisher retained only to fail closed, including automatic hooks.
# Commit and push reviewed changes explicitly to the ArctaRust repository.
param([string]$Message, [switch]$Auto)

throw 'ArctaRust legacy publisher is disabled; review and commit changes explicitly.'
