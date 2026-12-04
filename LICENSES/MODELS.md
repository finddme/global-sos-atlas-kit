# Local AI model: source and notices

The AI is off in the current build and no AI pack has been released for this edition. The model below is the one inherited from the Korea edition; it is the baseline for the model comparison that will choose this edition's model.

## Gemma 4 E2B IT · Q4_0 (verified 2026-11-17)

- Original model: Google / Google DeepMind, [model card](https://huggingface.co/google/gemma-4-E2B-it).
- GGUF conversion and distribution: [ggml-org/gemma-4-E2B-it-GGUF](https://huggingface.co/ggml-org/gemma-4-E2B-it-GGUF).
- Pinned revision: `2a8538c2e2d4687953a86c422c7c623cfd022880`.
- File: `gemma-4-E2B-it-Q4_0.gguf`, 2,841,481,184 bytes.
- SHA-256: `8e30dff3ac4c8434c49a7036fa15564bdbb6044e42bf04550bf1a096ad7e6a52`, checked against the distributor's LFS hash.
- Licence: Apache-2.0; the [full text](Apache-2.0.txt) is kept. Original notices are kept, and any change of ours would be marked. Neither the model's authors nor the GGUF distributor are presented as makers of Global SOS Atlas Kit or as endorsing it.
- The weights are not fine-tuned or modified. Only the app's prompts and search handling are ours. The multimodal projector is not included (text only).
- Because GitHub Releases limits a file to 2 GB, an AI pack splits this GGUF into two parts with llama.cpp's `llama-gguf-split`. Weights and tensors are unchanged and llama.cpp reads the two parts as one model. Each part's SHA-256 is in the release's `data/assets.json`.
- See also the distributor's [record of the original model revision](https://huggingface.co/ggml-org/gemma-4-E2B-it-GGUF/blob/2a8538c2e2d4687953a86c422c7c623cfd022880/.src_sha).

The app source (AGPL-3.0-only) and the model weights (Apache-2.0) are licensed separately. This file is not a guarantee of the model's accuracy or a certification by any medical or emergency body.
