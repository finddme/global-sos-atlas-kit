# 로컬 AI 모델 출처와 고지

## Gemma 4 E2B IT · Q4_0 (2026-11-17 검증)

- 원 모델: Google / Google DeepMind, [모델 카드](https://huggingface.co/google/gemma-4-E2B-it).
- GGUF 변환·배포: [ggml-org/gemma-4-E2B-it-GGUF](https://huggingface.co/ggml-org/gemma-4-E2B-it-GGUF).
- 고정 리비전: `2a8538c2e2d4687953a86c422c7c623cfd022880`.
- 파일: `gemma-4-E2B-it-Q4_0.gguf` / 2,841,481,184바이트.
- SHA-256: `8e30dff3ac4c8434c49a7036fa15564bdbb6044e42bf04550bf1a096ad7e6a52`. 배포처 LFS 해시와 다운로드 파일을 대조했다.
- 라이선스: Apache-2.0. [라이선스 전문](Apache-2.0.txt)을 보존한다. 원저작자 고지·동봉 NOTICE가 있다면 유지하고, 자체 수정시 변경 사실을 표시한다. 모델 제공자와 GGUF 제공자를 Global SOS Atlas Kit의 제작자로 표시하거나 보증을 주장하지 않는다.
- Global SOS Atlas Kit는 이 GGUF를 추가 학습/가중치 수정하지 않았다. 앱의 프롬프트·검색 처리만 별도로 작성한다. 멀티모달 프로젝터는 이번 텍스트 전용 구성에 포함하지 않는다.
- 배포판의 AI 추가팩은 GitHub Releases의 파일당 2GB 제한 때문에 이 GGUF를 llama.cpp의 `llama-gguf-split`으로 두 조각(`gemma4-E2B-Q4_0-00001-of-00002.gguf`, `-00002-of-00002.gguf`)으로 나눈 것이다. 가중치와 텐서는 바꾸지 않았고 llama.cpp가 두 조각을 하나의 모델로 읽는다. 조각별 SHA-256은 배포판 `data/assets.json`에 있다.
- GGUF 배포처의 [원 모델 리비전 기록](https://huggingface.co/ggml-org/gemma-4-E2B-it-GGUF/blob/2a8538c2e2d4687953a86c422c7c623cfd022880/.src_sha)도 참조한다. 배포시 위 출처 URL·리비전·해시와 라이선스 전문을 유지한다.

앱 소스의 AGPL-3.0-only와 모델 가중치의 Apache-2.0는 서로 별도다. 이 문서는 모델의 정확도 보증이나 의료·재난 기관의 인증을 뜻하지 않는다.
