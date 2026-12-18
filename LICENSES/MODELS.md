# Local AI model: source and notices

The model was chosen in the plan 4 model test (2026-12-18). Gemma 4 E2B, Gemma 4 E4B, Qwen3.5 4B and Granite 4.1 3B each answered the same English and multilingual questions once through the app. The answers were graded blind against the kit documents.

## Qwen3.5 4B · Q4_K_M (verified 2026-12-17)

- Original model: Qwen team, Alibaba Cloud, [model card](https://huggingface.co/Qwen/Qwen3.5-4B).
- GGUF conversion and distribution: [unsloth/Qwen3.5-4B-GGUF](https://huggingface.co/unsloth/Qwen3.5-4B-GGUF).
- Pinned revision: `e87f176479d0855a907a41277aca2f8ee7a09523`.
- File: `Qwen3.5-4B-Q4_K_M.gguf`, 2,740,937,888 bytes.
- SHA-256: `00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4`, checked against the distributor's LFS hash.
- Licence: Apache-2.0; the [full text](Apache-2.0.txt) is kept. Original notices are kept, and any change of ours would be marked. Neither the model's authors nor the GGUF distributor are presented as makers of Global SOS Atlas Kit or as endorsing it.
- The weights are not fine-tuned or modified; the GGUF is the distributor's quantization. Only the app's prompts and search handling are ours. The app runs the model with its thinking mode off.
- Because GitHub Releases limits a file to 2 GB, an AI pack splits this GGUF into two parts with llama.cpp's `llama-gguf-split`. Weights and tensors are unchanged and llama.cpp reads the two parts as one model. Each part's SHA-256 is in the release's `data/assets.json`.

The app source (AGPL-3.0-only) and the model weights (Apache-2.0) are licensed separately. This file is not a guarantee of the model's accuracy or a certification by any medical or emergency body.
