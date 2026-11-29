# Códigos de diagnóstico

Cada código que o `calyx check` (e o resto da CLI) dá, com as mensagens
que ele traz. Um código mantém o sentido e nunca é reaproveitado para
outra coisa ([estabilidade](estabilidade.md)); este arquivo é gerado do
código-fonte, e um teste (`compiler/calyx-check/tests/codes.rs`) confere
que ele está em dia. `E` é erro (o programa não roda), `W` é aviso.
`{}` numa mensagem é um nome ou um valor do programa. O que cada
verificação quer dizer está na [spec](spec/calyx.md).

| Código | Mensagens |
|---|---|
| `E0001` | unexpected character |
| `E0002` | unterminated string |
| `E0003` | unterminated multi-line text |
| `E0004` | Calyx does not use ';' |
| `E0005` | invalid escape sequence |
| `E0006` | tab used for indentation |
| `E0007` | indentation does not match any outer block |
| `E0100` | syntax error |
| `E0101` | 'continue=' is not supported yet (planned for a later milestone)<br>'{what}' is not supported yet (planned for {milestone})<br>graphs that call each other in a circle are not supported |
| `E0102` | expected an expression<br>unknown eval property<br>unknown model property<br>unknown router property |
| `E0103` | unexpected input at the end of the line |
| `E0104` | expected a policy rule<br>expected a statement<br>expected the end of the 'for each' body |
| `E0105` | expected 'in'<br>number too large |
| `E0106` | unexpected indentation |
| `E0107` | 'for each' must be assigned to a name |
| `E0108` | a block is its steps ('name = value'), then the value it gives<br>a loop's body is its steps and what each turn gives, then 'on limit: ...'<br>a round's body is its steps, then 'next value'<br>in a block, steps run in the order they are written: 'after' is not needed<br>unknown agent event<br>unknown agent property |
| `E0109` | expected a precondition |
| `E0111` | an entity is identified by a key<br>expected 'return' or 'next' in a handler<br>expected 'state' or 'on' in an entity |
| `E0112` | a 'receive' handles only 'on timeout'<br>expected 'on timeout:'<br>expected 'timeout'<br>expected the end of the 'receive' |
| `E0113` | a race handles only 'on none'<br>expected a branch of the race |
| `E0114` | an 'if' in an expression needs its 'else' |
| `E0115` | *(mensagem montada no código)* |
| `E0201` | field declared twice<br>name already declared<br>name is reserved for a built-in type |
| `E0202` | unknown type |
| `E0203` | inline record and variant types must be declared with 'type'<br>wrong number of type arguments |
| `E0204` | 'max' only applies to lists |
| `E0301` | tool property declared twice<br>unknown tool property |
| `E0302` | tool has no effect |
| `E0303` | invalid effect |
| `E0304` | 'write once' tool needs a policy for uncertain outcomes |
| `E0305` | invalid value for 'max_output'<br>invalid value for '{}' |
| `E0306` | idempotency key is not a parameter of the tool<br>invalid eval cases<br>invalid eval repeat<br>invalid eval score<br>invalid router policy |
| `E0307` | 'resource' names something that is not a parameter |
| `E0401` | unknown name in text |
| `E0402` | invalid interpolation |
| `E0403` | a '{...}' in a text computes; it does not call |
| `E0501` | name already used<br>parameter declared twice |
| `E0502` | unknown limit |
| `E0503` | invalid value for '{}' |
| `E0504` | graph has no 'return' |
| `E0505` | graph has more than one 'return' |
| `E0506` | nodes depend on each other in a cycle |
| `E0507` | 'unordered' needs two steps or more<br>steps declared 'unordered' are ordered |
| `E0510` | a graph that calls itself needs 'decreases' |
| `E0511` | 'decreases' names a parameter that is not a 'Nat'<br>'decreases' names something that is not a parameter |
| `E0512` | a call to itself must make the 'decreases' parameter smaller |
| `E0601` | declaration used as a value |
| `E0602` | unknown model<br>unknown name<br>unknown prompt<br>unknown skill |
| `E0603` | unknown field |
| `E0604` | this value cannot be called |
| `E0605` | a model is called with a prompt |
| `E0606` | a prompt must be sent to a model |
| `E0607` | a model takes a single prompt<br>argument given twice<br>missing arguments<br>too many arguments |
| `E0608` | argument has the wrong type<br>the entity's key has the wrong type |
| `E0609` | 'for each' over a value that is not a list<br>'for' over a value that is not a list<br>fan-out over a value that is not a list |
| `E0610` | returned value has the wrong type |
| `E0611` | list elements have different types<br>the map's {what} have different types |
| `E0612` | unknown argument |
| `E0613` | operator '{op}' does not apply to these types<br>operator does not apply to this type |
| `E0614` | condition is not a 'Bool' |
| `E0615` | branches give different types |
| `E0616` | 'match' needs a value with variants |
| `E0617` | not a variant of this type |
| `E0618` | more names than the variant has fields |
| `E0619` | 'match' does not cover every variant |
| `E0620` | variant matched twice |
| `E0621` | a loop's body must end in 'done' or 'next' |
| `E0622` | 'next' gives a value of another type |
| `E0623` | 'on limit: last' needs 'done' and the loop value to have the same type |
| `E0624` | '{word}' outside the end of a loop body |
| `E0625` | '{name}' is missing fields<br>fields are given by name<br>this variant has no fields<br>values of this type are built from its variants |
| `E0626` | not a tool |
| `E0627` | a tool used by an agent needs 'max_output' |
| `E0628` | 'max_turns' must be at least 1<br>an agent needs 'max_turns'<br>an agent needs a 'task' |
| `E0629` | 'final_answer' is for agents<br>'last' is for loops<br>an agent must say what happens 'on {event}' |
| `E0630` | variant name declared by several types |
| `E0631` | 'verify' must call a 'read' tool<br>'verify' must call a tool |
| `E0632` | 'verify' argument has the wrong type<br>'verify' arguments must be parameters of the tool<br>wrong number of arguments for the 'verify' tool |
| `E0633` | 'verify' tool must return 'Bool' or a list of the tool's answer<br>the 'verify' tool of a batch returns the items already applied |
| `E0634` | this policy needs a tool that returns 'Unit' |
| `E0635` | 'checks' must name a record type |
| `E0636` | 'requires' needs a write tool that declares 'checks'<br>'requires' only applies to tool calls |
| `E0637` | 'batch' must name a list parameter of the tool<br>a 'batch' tool is a 'write once' that verifies<br>a 'batch' tool returns 'Unit' |
| `E0638` | 'requires' may only use operators and values |
| `E0639` | 'after' names something that is not a step<br>'unordered' names something that is not a step<br>a step cannot come after itself |
| `E0640` | an agent cannot use a 'write once' tool |
| `E0641` | 'on_uncertain' is only for 'write once' tools |
| `E0642` | a sandbox must be lent to the tool |
| `E0643` | the tool needs '{}', not '{}' |
| `E0644` | items of a 'for each' cannot edit the same sandbox |
| `E0645` | two uses of a sandbox that could run at the same time, one editing it |
| `E0646` | a tool borrows a sandbox for each call<br>only a 'Sandbox' can be borrowed<br>only a 'Sandbox' can be lent<br>only tools borrow resources |
| `E0647` | a graph cannot return a sandbox<br>a lent sandbox only goes to a tool that borrows it<br>a sandbox is not a value a prompt can show<br>a sandbox is not a value a step can keep |
| `E0648` | a tool that edits a sandbox needs 'effect sandbox' |
| `E0649` | lend the agent's tool each sandbox it borrows |
| `E0650` | message handled twice<br>name used twice in the entity<br>parameter hides a name of the entity |
| `E0651` | a state's initial value must be a plain value<br>initial value of the wrong type |
| `E0652` | a handler answers, changes the state, or both |
| `E0653` | 'next' names something that is not a state field<br>a state field changed twice in one handler<br>new value of the wrong type |
| `E0654` | a handler cannot call models, tools, graphs or entities |
| `E0655` | '{verb}' needs an entity<br>the entity does not handle this message |
| `E0656` | 'ask' only reads, and this message changes the state<br>'send' to a message that only answers |
| `E0660` | a 'def' cannot call models, tools, graphs or entities |
| `E0661` | a 'def' cannot call itself |
| `E0662` | '[a:b]' cuts a list or a text, at whole-number positions<br>'{name}' does not take these arguments<br>a list's items are numbered<br>only a map or a list is read by '[...]'<br>the key is not of the map's key type |
| `E0663` | a list built with 'for' is pure |
| `E0664` | a name keeps its type |
| `E0665` | 'return' only at the end of a 'def'<br>a 'def' ends with 'return' |
| `E0670` | 'receive' needs a 'message' type |
| `E0671` | 'receive' needs a 'timeout'<br>the timeout is a duration written in the program |
| `E0672` | 'on timeout' gives a value of the wrong type<br>'on timeout' is a value, not a call<br>'receive' must say what happens 'on timeout' |
| `E0680` | a race needs at least two branches |
| `E0681` | two branches of a race with the same name |
| `E0682` | a race's condition is pure |
| `E0683` | a race needs 'on none' |
| `E0684` | 'on none' gives a value of another type |
| `E0685` | rounds end with the value they carry: 'done' gives a value of its type |
| `E0686` | 'race first N' needs 1 to as many winners as branches |
| `E0690` | unknown model in a router |
| `E0691` | a router needs at least two models |
| `E0692` | a router needs a policy<br>unknown router policy |
| `E0693` | a router's check is a 'def'<br>a router's check takes the answer and gives 'Bool' |
| `E0694` | the router's check takes another type |
| `E0695` | 'compensate' must call a tool<br>a compensation is a 'write' with an 'idempotency_key'<br>only a write can be compensated |
| `E0696` | compensation argument has the wrong type<br>compensation arguments must be parameters of the tool<br>wrong number of arguments for the compensation |
| `E0697` | 'compact ... at' needs a size above 0<br>'compact' needs a prompt from 'Text' to 'Text' |
| `E0698` | a skill needs a description<br>a skill needs its text<br>an agent with skills loads them with 'load_skill' |
| `E0699` | a map's keys must be texts |
| `E0701` | graph exceeds its declared effect |
| `E0702` | *(mensagem montada no código)* |
| `E0703` | *(mensagem montada no código)* |
| `E0704` | *(mensagem montada no código)* |
| `E0705` | *(mensagem montada no código)* |
| `E0720` | a policy for an unknown tool<br>the tool already has a policy |
| `E0721` | a policy with no rules<br>a policy's condition is true or false |
| `E0722` | not a parameter of the tool<br>not a tool<br>the value cannot come from there |
| `E0723` | this call breaks the policy of '{tool}' |
| `E0724` | the tool's policy keeps it from agents |
| `E0730` | an eval of an unknown graph |
| `E0731` | an eval needs a score<br>an eval needs its cases |
| `E0732` | an eval's graph cannot grade itself<br>an eval's score is a 'def' or a graph<br>an eval's score takes the answer and grades it |
| `E0733` | the score does not take what the graph answers |
| `E0734` | a judge only reads |
| `W0601` | 'write' tool without 'idempotency_key' |
| `W0602` | external writes without a defined order |
| `W0603` | the run reads an entity and sends back a value computed from it |
| `W0604` | a branch of a race writes outside the run |
| `W0605` | the same 'write once' call on every {what} |
| `W0606` | a write decided on a read of the same resource, without 'requires' |
| `W0607` | the items of a 'for each' write the same resource at once |
| `W0701` | tool '{}' is declared 'read', but its server does not say it is read-only |
| `W0702` | tool '{}' is a 'write' without a key, but its server does not say it is idempotent |
| `W0703` | tool '{}' is a 'write' with an 'idempotency_key', but its server says it does not honour keys |
| `W0801` | value is never used |
