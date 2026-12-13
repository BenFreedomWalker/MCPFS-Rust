# MCPFS-Rust
Written with ChatGPT<br>

I could not use Gitea's mcp because of hardware limitation <br>
so I asked ChatGPT to make this for me <br>


### Requirments
mcpfs.exe ,you can get it from <br>
https://github.com/BenFreedomWalker/MCPFS-Rust/releases/download/1.0.0/mcpfs.exe <br>
A model file ,something like gemma-4-e2b-it-rust.Q3_K_M.gguf<br>
and the llama-cpp <br>
https://github.com/ggml-org/llama.cpp/releases

### Setup
extract the llama-cpp and mcpfs-rust somewhere,copy and paste the two example files and <br>
also the model file inside the llama-cpp folder adjust the path's inside the Example files <br>
and then start the Llama with the Example shell code <br>

### Json
Json needs two changes, first is command path, path to mcpfs.exe <br>
Second is cwd, Working directory for the AI to use <br>
For example I have made a directory called Codes inside my D drive <br>
AI uses that directory <br>

### Shell code 
Just change the --model <br>

if in the start you see "setup: Added 12 MCP tools" ,then you are ready to go <br>
navigate to http://127.0.0.1:8080, then use your AI, ask it to make a directory <br>
or even write code inside that directory <br>

I have been using it for few days, I haven't seen any sort of bug yet, <br>
but if you see any , please feel free to open an issue <br>
