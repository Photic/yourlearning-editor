# OWLS Local AI: bundled components

- [DistilBART CNN 6-6](https://huggingface.co/sshleifer/distilbart-cnn-6-6), distributed as [Xenova's 8-bit ONNX conversion](https://huggingface.co/Xenova/distilbart-cnn-6-6/tree/6b476295a3cf27d5b20e8c8b847a54ab8e5d0df9) (Apache-2.0). The original conversion's model card is included in `models/distilbart-cnn-6-6/README.md`.
- [Transformers.js 3.8.1](https://github.com/huggingface/transformers.js/tree/3.8.1) (Apache-2.0, `Apache-2.0.txt`). Its browser build includes [Jinja 0.5.3](https://github.com/huggingface/jinja) (MIT, `Jinja-LICENSE.txt`) and [ONNX Runtime Web](https://github.com/microsoft/onnxruntime/tree/89f8206ba4) (MIT, `ONNX-Runtime-LICENSE.txt` and `ONNX-Runtime-NOTICES.txt`).

`scripts/bundle-local-ai.sh` records the exact source and checksum of each download. The runtime and model are used without modification.
